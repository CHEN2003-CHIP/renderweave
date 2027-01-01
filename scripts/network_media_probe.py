#!/usr/bin/env python3
"""Verify pinned remote HTML video/audio through decode and offline reuse."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import struct
import subprocess
import threading
import time
import wave
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import numpy as np


RATE = 48_000


def write_tone(path: Path, frequency: float, duration: float, amplitude: float) -> None:
    time_axis = np.arange(round(RATE * duration), dtype=np.float64) / RATE
    samples = np.clip(
        np.round(np.sin(2 * np.pi * frequency * time_axis) * amplitude * 32767),
        -32768,
        32767,
    ).astype("<i2")
    with wave.open(str(path), "wb") as output:
        output.setnchannels(1)
        output.setsampwidth(2)
        output.setframerate(RATE)
        output.writeframes(samples.tobytes())


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument("--output-dir", default="target/evidence/network-media")
    parser.add_argument("--result", default="docs/results/network-media.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    ffmpeg = (root / arguments.ffmpeg).resolve()
    output_dir = (root / arguments.output_dir).resolve()
    if output_dir.exists():
        shutil.rmtree(output_dir)
    output_dir.mkdir(parents=True)
    for required in (cli, ffmpeg):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")
    write_tone(output_dir / "sound-a.wav", 660, 0.6, 0.4)
    write_tone(output_dir / "sound-b.wav", 880, 0.6, 0.4)
    for name, color in (("clip-a.mp4", "#dc2828"), ("clip-b.mp4", "#28c850")):
        subprocess.run(
            [
                str(ffmpeg),
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                f"color=c={color}:s=160x90:r=10:d=0.6",
                "-an",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-crf",
                "10",
                "-g",
                "1",
                "-pix_fmt",
                "yuv420p",
                str(output_dir / name),
            ],
            check=True,
            timeout=30,
        )
    media = {
        "version": 1,
        "online": True,
        "requests": [],
        "files": {
            "/clip.mp4": (output_dir / "clip-a.mp4").read_bytes(),
            "/sound.wav": (output_dir / "sound-a.wav").read_bytes(),
        },
        "alternate": {
            "/clip.mp4": (output_dir / "clip-b.mp4").read_bytes(),
            "/sound.wav": (output_dir / "sound-b.wav").read_bytes(),
        },
    }

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self) -> None:  # noqa: N802
            media["requests"].append(self.path)
            if not media["online"]:
                self.send_error(503, "offline")
                return
            source = media["files"] if media["version"] == 1 else media["alternate"]
            if self.path not in source:
                self.send_error(404)
                return
            body = source[self.path]
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, _format: str, *args: object) -> None:
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    port = server.server_address[1]
    threading.Thread(target=server.serve_forever, daemon=True).start()
    page = output_dir / "page.html"
    page.write_text(
        f"""<!doctype html><html><head><style>
        html,body{{margin:0;width:160px;height:90px;overflow:hidden;background:#08121c}}
        video{{display:block;width:160px;height:90px;object-fit:fill}}
        </style></head><body><video src="http://127.0.0.1:{port}/clip.mp4" muted data-start="0" data-duration="0.6"></video><audio src="http://127.0.0.1:{port}/sound.wav" data-start="0" data-duration="0.6" data-volume="0.5"></audio></body></html>""",
        encoding="utf-8",
    )
    asset_cache = output_dir / "asset-cache"
    render_cache = output_dir / "render-cache"

    def render(name: str, *, online: bool, refresh: bool, configured: bool = True):
        media["online"] = online
        output = output_dir / f"{name}.mp4"
        environment = os.environ.copy()
        if configured:
            environment["RW_NETWORK_ALLOW"] = f"127.0.0.1:{port}"
            environment["RW_ASSET_CACHE_DIR"] = str(asset_cache)
        else:
            environment.pop("RW_NETWORK_ALLOW", None)
            environment.pop("RW_ASSET_CACHE_DIR", None)
        if refresh:
            environment["RW_NETWORK_REFRESH"] = "1"
        else:
            environment.pop("RW_NETWORK_REFRESH", None)
        started = time.perf_counter()
        completed = subprocess.run(
            [
                str(cli),
                "render-web",
                "--input",
                str(page),
                "--output",
                str(output),
                "--width",
                "160",
                "--height",
                "90",
                "--fps",
                "10",
                "--frames",
                "6",
                "--cache-dir",
                str(render_cache),
                "--ffmpeg",
                str(ffmpeg),
            ],
            env=environment,
            capture_output=True,
            text=True,
            timeout=60,
        )
        return completed, output, (time.perf_counter() - started) * 1000

    def inspect(output: Path):
        digest = hashlib.sha256(output.read_bytes()).hexdigest()
        raw_video = subprocess.check_output(
            [
                str(ffmpeg),
                "-v",
                "error",
                "-i",
                str(output),
                "-map",
                "0:v:0",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "-",
            ],
            timeout=30,
        )
        frames = np.frombuffer(raw_video, dtype=np.uint8).reshape(-1, 90, 160, 3)
        pixel = [int(value) for value in frames[3, 45, 80]]
        raw_audio = subprocess.check_output(
            [
                str(ffmpeg),
                "-v",
                "error",
                "-i",
                str(output),
                "-vn",
                "-ar",
                str(RATE),
                "-f",
                "f32le",
                "-",
            ],
            timeout=30,
        )
        stereo = np.frombuffer(raw_audio, dtype="<f4").reshape(-1, 2).mean(axis=1)
        segment = stereo[round(0.1 * RATE) : round(0.5 * RATE)]
        indices = np.arange(segment.size)
        tones = {
            str(frequency): float(
                abs(
                    np.sum(
                        segment
                        * np.exp(-2j * np.pi * frequency * indices / RATE)
                    )
                )
                * 2
                / segment.size
            )
            for frequency in (660, 880)
        }
        return digest, pixel, tones

    cold, cold_output, cold_wall = render("cold-v1", online=True, refresh=False)
    if cold.returncode != 0:
        raise RuntimeError(f"cold remote media failed: {cold.stderr}")
    cold_receipt = json.loads(cold.stdout)
    cold_hash, cold_pixel, cold_tones = inspect(cold_output)
    requests_after_cold = len(media["requests"])
    warm, warm_output, warm_wall = render("warm-v1", online=False, refresh=False)
    if warm.returncode != 0:
        raise RuntimeError(f"offline remote media failed: {warm.stderr}")
    warm_receipt = json.loads(warm.stdout)
    warm_hash, warm_pixel, warm_tones = inspect(warm_output)
    media["version"] = 2
    refreshed, refreshed_output, refreshed_wall = render(
        "refresh-v2", online=True, refresh=True
    )
    if refreshed.returncode != 0:
        raise RuntimeError(f"refresh remote media failed: {refreshed.stderr}")
    refreshed_receipt = json.loads(refreshed.stdout)
    refreshed_hash, refreshed_pixel, refreshed_tones = inspect(refreshed_output)
    offline_v2, offline_v2_output, offline_v2_wall = render(
        "warm-v2", online=False, refresh=False
    )
    if offline_v2.returncode != 0:
        raise RuntimeError(f"offline v2 remote media failed: {offline_v2.stderr}")
    offline_receipt = json.loads(offline_v2.stdout)
    offline_hash, offline_pixel, offline_tones = inspect(offline_v2_output)
    disabled, _, _ = render("disabled", online=True, refresh=False, configured=False)
    disabled_error = disabled.stderr.strip()

    checks = {
        "cold_fetched_two_media_files": requests_after_cold == 2,
        "cold_clip_red": cold_pixel[0] > 180 and cold_pixel[1] < 90,
        "cold_audio_660hz": abs(cold_tones["660"] - 0.141421) < 0.015,
        "warm_offline_succeeds": warm.returncode == 0,
        "warm_offline_artifact_hit": bool(warm_receipt["artifact_cache_hit"]),
        "warm_offline_hash_identical": warm_hash == cold_hash,
        "refresh_clip_green": refreshed_pixel[1] > 160 and refreshed_pixel[0] < 90,
        "refresh_audio_880hz": abs(refreshed_tones["880"] - 0.141421) < 0.015,
        "refresh_invalidates_artifact": not refreshed_receipt["artifact_cache_hit"],
        "refresh_changes_hash": refreshed_hash != cold_hash,
        "refreshed_offline_artifact_hit": bool(offline_receipt["artifact_cache_hit"]),
        "refreshed_offline_hash_identical": offline_hash == refreshed_hash,
        "default_policy_rejects_remote_media": disabled.returncode != 0
        and "network resource fetching is disabled" in disabled_error,
    }
    if not all(checks.values()):
        raise RuntimeError(
            f"remote media checks failed: {json.dumps(checks)}; pixels={cold_pixel},{refreshed_pixel}; tones={cold_tones},{refreshed_tones}; requests={media['requests']}; disabled={disabled_error!r}"
        )

    server.shutdown()
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.network-media-probe.v1",
        "cli": arguments.cli,
        "server_requests": media["requests"],
        "checks": checks,
        "runs": {
            "cold_v1": {
                "receipt": cold_receipt,
                "sha256": cold_hash,
                "pixel": cold_pixel,
                "tones": cold_tones,
                "external_wall_ms": cold_wall,
            },
            "warm_v1_offline": {
                "receipt": warm_receipt,
                "sha256": warm_hash,
                "pixel": warm_pixel,
                "tones": warm_tones,
                "external_wall_ms": warm_wall,
            },
            "refresh_v2": {
                "receipt": refreshed_receipt,
                "sha256": refreshed_hash,
                "pixel": refreshed_pixel,
                "tones": refreshed_tones,
                "external_wall_ms": refreshed_wall,
            },
            "warm_v2_offline": {
                "receipt": offline_receipt,
                "sha256": offline_hash,
                "pixel": offline_pixel,
                "tones": offline_tones,
                "external_wall_ms": offline_v2_wall,
            },
        },
        "disabled_error": disabled_error,
        "boundary": "Verified pinned remote H.264 video and mono WAV via HTML video/audio tags with local cache decode, audio mix, persistent decoder and cache invalidation. Remote posters, remote video source fallback, network streaming/seeking without pin, script-created media URLs, AES/HLS/DASH and DRM are not claimed.",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

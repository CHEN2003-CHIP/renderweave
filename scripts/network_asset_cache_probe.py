#!/usr/bin/env python3
"""Verify allowlisted, pinned network assets, offline reuse and cache invalidation."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import numpy as np
from PIL import Image


def colored_tile(version: int) -> bytes:
    import io

    color = (220, 40, 40) if version == 1 else (40, 200, 80)
    image = Image.new("RGB", (64, 64), color)
    output = io.BytesIO()
    image.save(output, format="PNG")
    return output.getvalue()


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument("--output-dir", default="target/evidence/network-assets")
    parser.add_argument("--result", default="docs/results/network-asset-cache.json")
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

    state = {"version": 1, "online": True, "hits": 0}

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self) -> None:  # noqa: N802
            state["hits"] += 1
            if not state["online"]:
                self.send_error(503, "offline")
                return
            if self.path == "/theme.css":
                body = b"html,body{margin:0;width:100%;height:100%;overflow:hidden;background-color:#111;background-image:url('tile.png');background-repeat:repeat;background-size:64px 64px}"
                content_type = "text/css"
            elif self.path == "/tile.png":
                body = colored_tile(state["version"])
                content_type = "image/png"
            else:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, _format: str, *args: object) -> None:
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    port = server.server_address[1]
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()

    page = output_dir / "page.html"
    page.write_text(
        f"""<!doctype html><html><head><link rel="stylesheet" href="http://127.0.0.1:{port}/theme.css"></head><body></body></html>""",
        encoding="utf-8",
    )
    asset_cache = output_dir / "asset-cache"
    render_cache = output_dir / "render-cache"

    def render(name: str, *, online: bool, refresh: bool, allowed_port: int | None = None):
        state["online"] = online
        output = output_dir / f"{name}.mp4"
        environment = os.environ.copy()
        environment["RW_NETWORK_ALLOW"] = f"127.0.0.1:{allowed_port or port}"
        environment["RW_ASSET_CACHE_DIR"] = str(asset_cache)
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
                "1",
                "--frames",
                "1",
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
        wall_ms = (time.perf_counter() - started) * 1000
        return completed, output, wall_ms

    def inspect(output: Path) -> tuple[str, list[int]]:
        digest = hashlib.sha256(output.read_bytes()).hexdigest()
        raw = subprocess.check_output(
            [
                str(ffmpeg),
                "-v",
                "error",
                "-i",
                str(output),
                "-frames:v",
                "1",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "-",
            ],
            timeout=30,
        )
        pixels = np.frombuffer(raw, dtype=np.uint8).reshape(90, 160, 3)
        return digest, [int(value) for value in pixels[80, 10]]

    cold, cold_output, cold_wall = render("cold-v1", online=True, refresh=False)
    if cold.returncode != 0:
        raise RuntimeError(f"cold network render failed: {cold.stderr}")
    cold_receipt = json.loads(cold.stdout)
    cold_hash, cold_pixel = inspect(cold_output)
    cached_after_cold = sorted(path.name for path in asset_cache.glob("*.bin"))

    warm, warm_output, warm_wall = render("warm-v1-offline", online=False, refresh=False)
    if warm.returncode != 0:
        raise RuntimeError(f"offline cached render failed: {warm.stderr}")
    warm_receipt = json.loads(warm.stdout)
    warm_hash, warm_pixel = inspect(warm_output)

    state["version"] = 2
    refreshed, refreshed_output, refreshed_wall = render(
        "refresh-v2", online=True, refresh=True
    )
    if refreshed.returncode != 0:
        raise RuntimeError(f"refresh render failed: {refreshed.stderr}")
    refreshed_receipt = json.loads(refreshed.stdout)
    refreshed_hash, refreshed_pixel = inspect(refreshed_output)

    offline_v2, offline_v2_output, offline_v2_wall = render(
        "warm-v2-offline", online=False, refresh=False
    )
    if offline_v2.returncode != 0:
        raise RuntimeError(f"offline v2 render failed: {offline_v2.stderr}")
    offline_v2_receipt = json.loads(offline_v2.stdout)
    offline_v2_hash, offline_v2_pixel = inspect(offline_v2_output)

    denied, _, _ = render(
        "denied", online=True, refresh=False, allowed_port=port + 1
    )
    denied_error = denied.stderr.strip()

    binary = sorted(asset_cache.glob("*.bin"))[0]
    original = binary.read_bytes()
    binary.write_bytes(bytes([original[0] ^ 0xFF]) + original[1:])
    tampered, _, _ = render("tampered", online=True, refresh=False)
    tampered_error = tampered.stderr.strip()
    binary.write_bytes(original)

    checks = {
        "cold_fetched_remote_css_and_relative_png": len(cached_after_cold) == 2,
        "cold_pixel_is_version_one_red": (
            cold_pixel[0] > 180 and cold_pixel[1] < 80 and cold_pixel[2] < 80
        ),
        "warm_offline_succeeds": warm.returncode == 0,
        "warm_offline_artifact_hit": bool(warm_receipt["artifact_cache_hit"]),
        "warm_offline_bytes_identical": warm_hash == cold_hash,
        "refresh_pixel_changes_to_green": (
            refreshed_pixel[1] > 160 and refreshed_pixel[0] < 90
        ),
        "refresh_invalidates_artifact": not refreshed_receipt["artifact_cache_hit"],
        "refresh_changes_output_hash": refreshed_hash != cold_hash,
        "refreshed_cache_reusable_offline": offline_v2.returncode == 0,
        "offline_v2_artifact_hit": bool(offline_v2_receipt["artifact_cache_hit"]),
        "offline_v2_hash_matches_refresh": offline_v2_hash == refreshed_hash,
        "disallowed_host_rejected": denied.returncode != 0
        and "not allowlisted" in denied_error,
        "tampered_body_rejected": tampered.returncode != 0
        and "SHA-256 verification" in tampered_error,
    }
    if not all(checks.values()):
        raise RuntimeError(
            f"network asset cache checks failed: {json.dumps(checks)}; pixels={cold_pixel},{warm_pixel},{refreshed_pixel},{offline_v2_pixel}; errors={denied_error!r},{tampered_error!r}"
        )

    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.network-asset-cache-probe.v1",
        "cli": arguments.cli,
        "server": {"authority": f"127.0.0.1:{port}", "requests": state["hits"]},
        "checks": checks,
        "asset_cache_files": sorted(path.name for path in asset_cache.iterdir()),
        "runs": {
            "cold_v1": {
                "receipt": cold_receipt,
                "sha256": cold_hash,
                "pixel": cold_pixel,
                "external_wall_ms": cold_wall,
            },
            "warm_v1_offline": {
                "receipt": warm_receipt,
                "sha256": warm_hash,
                "pixel": warm_pixel,
                "external_wall_ms": warm_wall,
            },
            "refresh_v2": {
                "receipt": refreshed_receipt,
                "sha256": refreshed_hash,
                "pixel": refreshed_pixel,
                "external_wall_ms": refreshed_wall,
            },
            "warm_v2_offline": {
                "receipt": offline_v2_receipt,
                "sha256": offline_v2_hash,
                "pixel": offline_v2_pixel,
                "external_wall_ms": offline_v2_wall,
            },
        },
        "denied_error": denied_error,
        "tampered_error": tampered_error,
        "controls": {
            "default_policy": "network disabled",
            "RW_NETWORK_ALLOW": "exact host:port allowlist used by probe",
            "RW_ASSET_CACHE_DIR": "required pinned body cache",
            "RW_NETWORK_REFRESH": "explicit per-process refresh; default reuses verified bytes",
            "redirects": "disabled",
            "timeout_seconds": 10,
            "size_limit_bytes": 67_108_864,
        },
        "boundary": "Verified remote CSS and a CSS-relative PNG through Blitz NetProvider plus render frame/artifact dependency hashing. Remote scripts, fonts beyond existing provider behavior, HTML media, data/streaming protocols and browser redirects are not claimed.",
    }
    server.shutdown()
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

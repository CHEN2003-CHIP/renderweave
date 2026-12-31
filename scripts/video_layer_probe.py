#!/usr/bin/env python3
"""Encode local MP4 video layers and verify timing, audio and loop behavior."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import statistics
import subprocess
import time
from pathlib import Path

import numpy as np


WIDTH = 64
HEIGHT = 36
RATE = 48_000


def run(
    command: list[str], *, timeout: int = 60, environment: dict[str, str] | None = None
) -> str:
    return subprocess.run(
        command,
        check=True,
        capture_output=True,
        text=True,
        timeout=timeout,
        env=environment,
    ).stdout


def classify(pixel: list[int]) -> str:
    red, green, blue = pixel
    if max(pixel) < 24:
        return "transparent-black"
    if red > 180 and blue < 120:
        return "red"
    if blue > 180 and red < 100:
        return "blue"
    return f"other({red},{green},{blue})"


def decode_rgb(ffmpeg: Path, video: Path) -> np.ndarray:
    raw = subprocess.check_output(
        [
            str(ffmpeg),
            "-v",
            "error",
            "-i",
            str(video),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ],
        timeout=30,
    )
    return np.frombuffer(raw, dtype=np.uint8).reshape(-1, HEIGHT, WIDTH, 3)


def render_page(
    cli: Path,
    ffmpeg: Path,
    page: Path,
    output: Path,
    frames: int,
    decoder: str = "persistent",
) -> dict:
    environment = os.environ.copy()
    if decoder == "oneshot":
        environment["RW_VIDEO_DECODER"] = "oneshot"
    else:
        environment.pop("RW_VIDEO_DECODER", None)
    started = time.perf_counter()
    receipt = json.loads(
        run(
            [
                str(cli),
                "render-web",
                "--input",
                str(page),
                "--output",
                str(output),
                "--width",
                str(WIDTH),
                "--height",
                str(HEIGHT),
                "--fps",
                "10",
                "--frames",
                str(frames),
                "--ffmpeg",
                str(ffmpeg),
            ],
            environment=environment,
        )
    )
    receipt["external_wall_ms"] = (time.perf_counter() - started) * 1000
    return receipt


def file_sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument("--output-dir", default="target/evidence/video-layer")
    parser.add_argument("--result", default="docs/results/web-video-layer.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    ffmpeg = (root / arguments.ffmpeg).resolve()
    output_dir = (root / arguments.output_dir).resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    for required in (cli, ffmpeg):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")

    run(
        [
            str(ffmpeg),
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=#ef4444:s=64x36:r=10:d=0.3",
            "-f",
            "lavfi",
            "-i",
            "color=c=#2563eb:s=64x36:r=10:d=0.3",
            "-filter_complex",
            "[0:v][1:v]concat=n=2:v=1:a=0,format=yuv420p[v]",
            "-map",
            "[v]",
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
            str(output_dir / "clip.mp4"),
        ]
    )
    run(
        [
            str(ffmpeg),
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=#22c55e:s=64x36:r=10:d=0.6",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=660:sample_rate=48000:duration=0.6",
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
            "-c:a",
            "aac",
            "-shortest",
            str(output_dir / "clip-av.mp4"),
        ]
    )
    style = "html,body{margin:0;width:100%;height:100%;background:#000;overflow:hidden}video{display:block;width:64px;height:36px}"
    pages = {
        "timeline": '<video src="clip.mp4" muted data-start="0.2" data-duration="0.3"></video>',
        "loop": '<video src="clip.mp4" muted loop data-duration="0.9"></video>',
        "audio_video": '<video src="clip-av.mp4"></video>',
    }
    for name, body in pages.items():
        (output_dir / f"{name}.html").write_text(
            f"<!doctype html><html><head><style>{style}</style></head><body>{body}</body></html>",
            encoding="utf-8",
        )

    timeline_receipt = render_page(
        cli, ffmpeg, output_dir / "timeline.html", output_dir / "timeline.mp4", 7
    )
    timeline = decode_rgb(ffmpeg, output_dir / "timeline.mp4")
    timeline_centers = [frame[18, 32].tolist() for frame in timeline]
    timeline_classes = [classify(pixel) for pixel in timeline_centers]
    expected_timeline = [
        "transparent-black",
        "transparent-black",
        "red",
        "red",
        "red",
        "blue",
        "blue",
    ]
    if timeline_classes != expected_timeline:
        raise RuntimeError(f"video timeline mismatch: {timeline_classes}")

    loop_receipt = render_page(
        cli, ffmpeg, output_dir / "loop.html", output_dir / "loop.mp4", 10
    )
    loop = decode_rgb(ffmpeg, output_dir / "loop.mp4")
    loop_centers = [frame[18, 32].tolist() for frame in loop]
    loop_classes = [classify(pixel) for pixel in loop_centers]
    expected_loop = ["red"] * 3 + ["blue"] * 3 + ["red"] * 3 + ["blue"]
    if loop_classes != expected_loop:
        raise RuntimeError(f"looped video mismatch: {loop_classes}")

    av_receipt = render_page(
        cli, ffmpeg, output_dir / "audio_video.html", output_dir / "audio-video.mp4", 4
    )
    audio = np.frombuffer(
        subprocess.check_output(
            [
                str(ffmpeg),
                "-v",
                "error",
                "-i",
                str(output_dir / "audio-video.mp4"),
                "-vn",
                "-ac",
                "1",
                "-ar",
                str(RATE),
                "-f",
                "f32le",
                "-",
            ],
            timeout=30,
        ),
        dtype="<f4",
    )
    indices = np.arange(audio.size)
    amplitude_660 = float(
        abs(np.sum(audio * np.exp(-2j * np.pi * 660 * indices / RATE)))
        * 2
        / audio.size
    )
    if audio.size != 4 * RATE // 10 or amplitude_660 < 0.10:
        raise RuntimeError(
            f"video-contained audio failed: samples={audio.size}, amplitude={amplitude_660}"
        )

    run(
        [
            str(ffmpeg),
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=64x36:rate=10:duration=3",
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
            str(output_dir / "bench.mp4"),
        ]
    )
    benchmark_page = output_dir / "decoder-benchmark.html"
    benchmark_page.write_text(
        f'<!doctype html><html><head><style>{style}</style></head><body><video src="bench.mp4" muted data-duration="3"></video></body></html>',
        encoding="utf-8",
    )
    benchmark_runs: dict[str, list[dict]] = {"oneshot": [], "persistent": []}
    repeats = 5
    for repeat in range(repeats):
        modes = ("oneshot", "persistent") if repeat % 2 == 0 else ("persistent", "oneshot")
        for decoder in modes:
            benchmark_output = output_dir / f"decoder-{decoder}-{repeat}.mp4"
            benchmark_receipt = render_page(
                cli,
                ffmpeg,
                benchmark_page,
                benchmark_output,
                30,
                decoder,
            )
            benchmark_runs[decoder].append(
                {
                    "repeat": repeat,
                    "elapsed_ms": benchmark_receipt["elapsed_ms"],
                    "external_wall_ms": benchmark_receipt["external_wall_ms"],
                    "bytes": benchmark_receipt["bytes"],
                    "sha256": file_sha256(benchmark_output),
                }
            )
    reference_hashes = {run["sha256"] for run in benchmark_runs["oneshot"]}
    persistent_hashes = {run["sha256"] for run in benchmark_runs["persistent"]}
    if len(reference_hashes) != 1 or persistent_hashes != reference_hashes:
        raise RuntimeError(
            f"persistent decoder changed output bytes: {reference_hashes} vs {persistent_hashes}"
        )
    decoder_medians = {
        mode: statistics.median(run["elapsed_ms"] for run in runs)
        for mode, runs in benchmark_runs.items()
    }
    external_medians = {
        mode: statistics.median(run["external_wall_ms"] for run in runs)
        for mode, runs in benchmark_runs.items()
    }

    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "cli": arguments.cli,
        "timeline": {
            "classes": timeline_classes,
            "center_rgb": timeline_centers,
            "receipt": timeline_receipt,
        },
        "loop": {
            "classes": loop_classes,
            "center_rgb": loop_centers,
            "receipt": loop_receipt,
        },
        "embedded_audio": {
            "decoded_samples": int(audio.size),
            "duration_s": audio.size / RATE,
            "amplitude_660hz": amplitude_660,
            "receipt": av_receipt,
        },
        "decoder_benchmark": {
            "frames": 30,
            "source": "64x36,10fps,3s testsrc2 H.264",
            "repeats": repeats,
            "runs": benchmark_runs,
            "median_elapsed_ms": decoder_medians,
            "median_external_wall_ms": external_medians,
            "speedup": decoder_medians["oneshot"] / decoder_medians["persistent"],
            "latency_reduction_percent": (
                1.0 - decoder_medians["persistent"] / decoder_medians["oneshot"]
            )
            * 100.0,
            "byte_identical": True,
            "sha256": next(iter(reference_hashes)),
        },
        "source_clips": {
            "clip.mp4": "64x36,10fps,0.3s red then 0.3s blue,H.264",
            "clip-av.mp4": "64x36,0.6s green,H.264 plus 660Hz AAC",
        },
        "boundary": "Offline local MP4 layers on one synthetic page; not arbitrary codecs, DRM, network media, CSS object-fit or model-token evidence",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

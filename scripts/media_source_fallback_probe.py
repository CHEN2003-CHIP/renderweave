#!/usr/bin/env python3
"""Verify static video/audio source-child fallback and audio-only source parsing."""

from __future__ import annotations

import argparse
import json
import math
import struct
import subprocess
import time
import wave
from pathlib import Path

import numpy as np


PAGE = """<!doctype html><html><head><style>
html,body{margin:0;width:100%;height:100%;background:#000;overflow:hidden}
video{position:absolute;left:0;top:0;width:48px;height:30px;display:block}
</style></head><body>
<video muted><source src="missing.mp4" type="video/mp4"><source src="bad.mp4" type="video/mp4"><source src="good.mp4" type="video/mp4"></video>
<audio><source src="tone.wav" type="audio/wav"></audio>
</body></html>"""


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument("--output-dir", default="target/evidence/source-fallback")
    parser.add_argument("--result", default="docs/results/media-source-fallback.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    ffmpeg = (root / arguments.ffmpeg).resolve()
    output_dir = (root / arguments.output_dir).resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    for required in (cli, ffmpeg):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")
    (output_dir / "bad.mp4").write_bytes(b"not an mp4")
    subprocess.run(
        [
            str(ffmpeg), "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi",
            "-i", "color=c=#22c55e:s=48x30:r=10:d=0.4", "-c:v", "libx264",
            "-preset", "ultrafast", "-crf", "10", "-g", "1", "-pix_fmt", "yuv420p",
            str(output_dir / "good.mp4"),
        ],
        check=True,
        timeout=30,
    )
    rate = 48_000
    frames = rate * 4 // 10
    with wave.open(str(output_dir / "tone.wav"), "wb") as output:
        output.setnchannels(1)
        output.setsampwidth(2)
        output.setframerate(rate)
        output.writeframes(
            b"".join(
                struct.pack("<h", round(32767 * 0.25 * math.sin(2 * math.pi * 660 * i / rate)))
                for i in range(frames)
            )
        )
    page = output_dir / "page.html"
    page.write_text(PAGE, encoding="utf-8")
    video = output_dir / "output.mp4"
    started = time.perf_counter()
    receipt = json.loads(
        subprocess.run(
            [
                str(cli), "render-web", "--input", str(page), "--output", str(video),
                "--width", "80", "--height", "50", "--fps", "10", "--frames", "4",
                "--ffmpeg", str(ffmpeg),
            ],
            check=True,
            capture_output=True,
            text=True,
            timeout=60,
        ).stdout
    )
    wall_ms = (time.perf_counter() - started) * 1000
    rgb = np.frombuffer(
        subprocess.check_output(
            [str(ffmpeg), "-v", "error", "-i", str(video), "-f", "rawvideo", "-pix_fmt", "rgb24", "-"],
            timeout=30,
        ),
        dtype=np.uint8,
    ).reshape(-1, 50, 80, 3)
    audio = np.frombuffer(
        subprocess.check_output(
            [
                str(ffmpeg), "-v", "error", "-i", str(video), "-vn", "-ac", "1",
                "-ar", str(rate), "-f", "f32le", "-",
            ],
            timeout=30,
        ),
        dtype="<f4",
    )
    centers = [frame[10, 10].tolist() for frame in rgb]
    green = all(pixel[1] > 150 and pixel[0] < 120 for pixel in centers)
    indices = np.arange(audio.size)
    amplitude = float(
        abs(np.sum(audio * np.exp(-2j * np.pi * 660 * indices / rate))) * 2 / audio.size
    )
    if len(rgb) != 4 or not green or audio.size != frames or amplitude < 0.15:
        raise RuntimeError(
            f"fallback failed: centers={centers}, samples={audio.size}, amplitude={amplitude}"
        )
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "receipt": receipt,
        "external_wall_ms": wall_ms,
        "video_centers": centers,
        "video_green": green,
        "audio_samples": int(audio.size),
        "audio_duration_s": audio.size / rate,
        "amplitude_660hz": amplitude,
        "video_candidates": ["missing.mp4", "bad.mp4", "good.mp4"],
        "selected_video": "good.mp4",
        "selected_audio_source": "tone.wav",
        "boundary": "Static source-child candidates only; video probes in DOM order, audio uses first local audio source, dynamic source-child fallback remains open",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

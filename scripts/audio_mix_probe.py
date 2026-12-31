#!/usr/bin/env python3
"""Encode declarative HTML audio tracks and verify the mixed AAC timeline."""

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


RATE = 48_000


def write_tone(path: Path, frequency: float, duration: float, amplitude: float) -> None:
    sample_rate = 8_000
    frames = round(sample_rate * duration)
    with wave.open(str(path), "wb") as output:
        output.setnchannels(1)
        output.setsampwidth(2)
        output.setframerate(sample_rate)
        output.writeframes(
            b"".join(
                struct.pack(
                    "<h",
                    round(
                        32767
                        * amplitude
                        * math.sin(2 * math.pi * frequency * index / sample_rate)
                    ),
                )
                for index in range(frames)
            )
        )


def window_metrics(samples: np.ndarray, start: float, end: float) -> dict[str, float]:
    segment = samples[round(start * RATE) : round(end * RATE)]
    indices = np.arange(segment.size)
    amplitudes = {}
    for frequency in (440, 880):
        amplitudes[str(frequency)] = float(
            abs(
                np.sum(
                    segment * np.exp(-2j * np.pi * frequency * indices / RATE)
                )
            )
            * 2
            / segment.size
        )
    return {
        "rms": float(np.sqrt(np.mean(segment**2))),
        "amplitude_440hz": amplitudes["440"],
        "amplitude_880hz": amplitudes["880"],
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument("--output-dir", default="target/evidence/audio-mix")
    parser.add_argument("--result", default="docs/results/web-audio-mix.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    ffmpeg = (root / arguments.ffmpeg).resolve()
    ffprobe = ffmpeg.with_name("ffprobe.exe")
    output_dir = (root / arguments.output_dir).resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    for required in (cli, ffmpeg, ffprobe):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")

    write_tone(output_dir / "tone-a.wav", 440, 0.35, 0.40)
    write_tone(output_dir / "tone-b.wav", 880, 0.30, 0.20)
    page = output_dir / "page.html"
    page.write_text(
        """<!doctype html><html><head><style>
        html,body{margin:0;width:100%;height:100%;background:#08121c;overflow:hidden}
        #box{position:absolute;top:20px;left:8px;width:24px;height:24px;background:#22c55e}
        </style></head><body><div id="box"></div>
        <audio src="tone-a.wav" data-duration="0.3" data-volume="0.5"></audio>
        <audio src="tone-b.wav" data-start="0.2" data-duration="0.25"></audio>
        <script>const box=document.getElementById('box');globalThis.__rw_set_time=seconds=>{
          box.style.left=`${8+Math.round(seconds*100)}px`;
          box.style.top=`${20+Math.round(Math.sin(seconds*3)*6)}px`;
        };</script></body></html>""",
        encoding="utf-8",
    )
    video = output_dir / "output.mp4"
    started = time.perf_counter()
    encoded = subprocess.run(
        [
            str(cli),
            "render-web",
            "--input",
            str(page),
            "--output",
            str(video),
            "--width",
            "160",
            "--height",
            "90",
            "--fps",
            "10",
            "--frames",
            "6",
            "--ffmpeg",
            str(ffmpeg),
        ],
        check=True,
        capture_output=True,
        text=True,
        timeout=60,
    )
    wall_ms = (time.perf_counter() - started) * 1000
    receipt = json.loads(encoded.stdout)
    probed = subprocess.run(
        [
            str(ffprobe),
            "-v",
            "error",
            "-show_entries",
            "format=duration,size:stream=codec_type,codec_name,width,height,nb_frames,sample_rate,channels,duration",
            "-of",
            "json",
            str(video),
        ],
        check=True,
        capture_output=True,
        text=True,
        timeout=30,
    )
    metadata = json.loads(probed.stdout)
    streams = {stream["codec_type"]: stream for stream in metadata["streams"]}
    decoded = subprocess.check_output(
        [
            str(ffmpeg),
            "-v",
            "error",
            "-i",
            str(video),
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
    )
    samples = np.frombuffer(decoded, dtype="<f4")
    windows = {
        "track_a_only": window_metrics(samples, 0.04, 0.15),
        "overlap": window_metrics(samples, 0.23, 0.29),
        "track_b_only": window_metrics(samples, 0.34, 0.42),
        "silence_tail": window_metrics(samples, 0.50, 0.57),
    }
    if streams["video"]["nb_frames"] != "6" or streams["video"]["duration"] != "0.600000":
        raise RuntimeError(f"unexpected video stream: {streams['video']}")
    if streams["audio"]["channels"] != 2 or streams["audio"]["sample_rate"] != "48000":
        raise RuntimeError(f"unexpected audio stream: {streams['audio']}")
    if not (
        windows["track_a_only"]["amplitude_440hz"] > 0.15
        and windows["track_a_only"]["amplitude_880hz"] < 0.03
        and windows["overlap"]["amplitude_440hz"] > 0.15
        and windows["overlap"]["amplitude_880hz"] > 0.15
        and windows["track_b_only"]["amplitude_880hz"] > 0.15
        and windows["track_b_only"]["amplitude_440hz"] < 0.03
        and windows["silence_tail"]["rms"] < 0.002
    ):
        raise RuntimeError(f"mixed audio timeline failed spectral checks: {windows}")

    loop_page = output_dir / "loop.html"
    source = page.read_text(encoding="utf-8")
    audio_start = source.index("<audio")
    script_start = source.index("<script>")
    loop_page.write_text(
        source[:audio_start]
        + '<audio src="tone-b.wav" loop data-start="0.1" data-duration="0.45" data-volume="0.5"></audio>'
        + source[script_start:],
        encoding="utf-8",
    )
    loop_video = output_dir / "loop.mp4"
    loop_receipt = json.loads(
        subprocess.run(
            [
                str(cli),
                "render-web",
                "--input",
                str(loop_page),
                "--output",
                str(loop_video),
                "--width",
                "160",
                "--height",
                "90",
                "--fps",
                "10",
                "--frames",
                "6",
                "--ffmpeg",
                str(ffmpeg),
            ],
            check=True,
            capture_output=True,
            text=True,
            timeout=60,
        ).stdout
    )
    loop_samples = np.frombuffer(
        subprocess.check_output(
            [
                str(ffmpeg),
                "-v",
                "error",
                "-i",
                str(loop_video),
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
    loop_windows = {
        "before_start": window_metrics(loop_samples, 0.0, 0.08),
        "first_source_pass": window_metrics(loop_samples, 0.12, 0.20),
        "second_source_pass": window_metrics(loop_samples, 0.32, 0.40),
        "late_repeat": window_metrics(loop_samples, 0.42, 0.50),
        "after_end": window_metrics(loop_samples, 0.56, 0.60),
    }
    loop_levels = [
        loop_windows[name]["rms"]
        for name in ("first_source_pass", "second_source_pass", "late_repeat")
    ]
    if not (
        loop_windows["before_start"]["rms"] < 0.002
        and all(level > 0.05 for level in loop_levels)
        and max(loop_levels) - min(loop_levels) < 0.005
        and loop_windows["after_end"]["rms"] < 0.002
        and loop_samples.size == samples.size
    ):
        raise RuntimeError(f"looped audio timeline failed checks: {loop_windows}")
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "cli": arguments.cli,
        "video": streams["video"],
        "audio": streams["audio"],
        "format": metadata["format"],
        "decoded_samples": int(samples.size),
        "decoded_duration_s": samples.size / RATE,
        "spectral_windows": windows,
        "receipt": receipt,
        "loop": {
            "decoded_samples": int(loop_samples.size),
            "rms_windows": {
                name: metrics["rms"] for name, metrics in loop_windows.items()
            },
            "receipt": loop_receipt,
        },
        "wall_ms_including_process_start": wall_ms,
        "track_contract": {
            "a": {"source_hz": 440, "gain": 0.5, "source_amplitude": 0.4},
            "b": {"start_s": 0.2, "duration_s": 0.25, "source_amplitude": 0.2},
        },
        "boundary": "Debug or release result follows the invoked CLI path; six-frame 160x90 synthetic page and two sine tracks, not arbitrary audio or model-token evidence",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

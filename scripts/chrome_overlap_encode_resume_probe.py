#!/usr/bin/env python3
"""Fault-inject cancellation and verify restart with overlapped encoding."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import subprocess
import time


ROOT = Path(__file__).resolve().parents[1]
PROJECT = ROOT / "target/upstream-hyperframes-b458ab3/registry/examples/path-traced-3d/index.html"
RWEAWE = ROOT / "target/release/rweave.exe"
REPORT = ROOT / "docs/results/chrome-overlap-resume.json"


def command(args: argparse.Namespace, output: Path, progress: Path, cancel: Path) -> list[str]:
    return [
        str(args.rweave),
        "render-web",
        "--backend",
        "chrome",
        "--chrome",
        str(args.chrome),
        "--input",
        str(PROJECT),
        "--output",
        str(output),
        "--width",
        "320",
        "--height",
        "180",
        "--fps",
        "30",
        "--frames",
        str(args.frames),
        "--workers",
        "2",
        "--ffmpeg",
        str(args.ffmpeg),
        "--crf",
        "18",
        "--preset",
        "medium",
        "--cache-dir",
        str(args.cache),
        "--cache-max-bytes",
        "0",
        "--chunk-frames",
        "3",
        "--encode-workers",
        "2",
        "--chrome-capture-mode",
        "screenshot",
        "--overlap-encode",
        "--progress-file",
        str(progress),
        "--cancel-file",
        str(cancel),
    ]


def psnr(ffmpeg: Path, left: Path, right: Path) -> float:
    result = subprocess.run(
        [str(ffmpeg), "-hide_banner", "-i", str(left), "-i", str(right), "-lavfi", "psnr", "-f", "null", "-"],
        cwd=ROOT,
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
        text=True,
    )
    match = re.search(r"average:([0-9.]+|inf)", result.stderr)
    if match is None:
        raise RuntimeError("cannot parse FFmpeg PSNR result")
    return 100.0 if match.group(1) == "inf" else float(match.group(1))


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--chrome", type=Path, required=True)
    parser.add_argument("--ffmpeg", type=Path, default=Path("ffmpeg"))
    parser.add_argument("--rweave", type=Path, default=RWEAWE)
    parser.add_argument("--frames", type=int, default=90)
    parser.add_argument("--report", type=Path, default=REPORT)
    args = parser.parse_args()
    for required in (args.chrome, args.rweave, PROJECT):
        if not required.is_file():
            parser.error(f"missing prerequisite: {required}")
    artifacts = ROOT / "target/external-acceptance" / f"chrome-overlap-resume-{time.time_ns()}"
    artifacts.mkdir(parents=True)
    args.cache = artifacts / "cache"
    cancelled = artifacts / "cancelled.mp4"
    resumed = artifacts / "resumed.mp4"
    progress = artifacts / "progress.json"
    cancel = artifacts / "cancel.marker"
    process = subprocess.Popen(
        command(args, cancelled, progress, cancel),
        cwd=ROOT,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    deadline = time.monotonic() + 60.0
    observed = None
    while time.monotonic() < deadline and process.poll() is None:
        try:
            observed = json.loads(progress.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            observed = None
        if (
            observed
            and observed.get("phase") == "capturing_and_encoding"
            and observed.get("frames_ready", 0) >= 4
            and observed.get("frames_ready", 0) < args.frames
        ):
            cancel.write_text("cancel overlap probe\n", encoding="utf-8")
            break
        time.sleep(0.02)
    else:
        process.kill()
        raise RuntimeError("render did not expose an in-flight frame boundary for injection")
    stdout, stderr = process.communicate(timeout=60)
    final_progress = json.loads(progress.read_text(encoding="utf-8"))
    if process.returncode == 0 or cancelled.exists():
        raise RuntimeError(f"cancelled render published output: {stdout} {stderr}")
    if final_progress.get("state") != "cancelled":
        raise RuntimeError(f"progress did not end in cancelled: {final_progress}")
    cancel.unlink()
    resumed_process = subprocess.run(
        command(args, resumed, progress, cancel),
        cwd=ROOT,
        check=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    receipt = json.loads(resumed_process.stdout)
    baseline_command = command(
        args,
        artifacts / "baseline.mp4",
        artifacts / "baseline-progress.json",
        artifacts / "unused.marker",
    )
    baseline_command[baseline_command.index("--cache-dir") + 1] = str(
        artifacts / "baseline-cache"
    )
    baseline_process = subprocess.run(
        baseline_command,
        cwd=ROOT,
        check=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    baseline = json.loads(baseline_process.stdout)
    quality = psnr(args.ffmpeg, artifacts / "baseline.mp4", resumed)
    if quality < 45.0:
        raise RuntimeError(f"resumed output fell below 45 dB PSNR: {quality}")
    if not receipt.get("overlap_encode") or receipt.get("cache_hits", 0) < 1:
        raise RuntimeError(f"resume did not reuse checkpoints: {receipt}")
    report = {
        "schema": "renderweave.chrome-overlap-encode-resume.v1",
        "result": "passed",
        "controls": {"frames": args.frames, "chunk_frames": 3, "encode_workers": 2},
        "cancelled_attempt": {
            "exit_code": process.returncode,
            "published_output": cancelled.exists(),
            "observed_progress": observed,
            "final_progress": final_progress,
        },
        "resumed_attempt": receipt,
        "baseline": baseline,
        "quality": {"decoded_psnr_db": quality, "gate_db": 45.0},
    }
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    summary = {
        "result": report["result"],
        "resume": {
            "cache_hits": receipt.get("cache_hits"),
            "segments_reused": receipt.get("segments_reused"),
            "segments_created": receipt.get("segments_created"),
            "psnr_db": quality,
        },
        "cancelled_exit": process.returncode,
    }
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Alternate two RenderWeave binaries on the media-rich complete-render workload."""

from __future__ import annotations

import argparse
import hashlib
import json
import platform
import shutil
import statistics
import subprocess
import time
from datetime import datetime, timezone
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent


def arguments() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--fixture", type=Path, default=ROOT / "fixtures/web/media-rich-1080")
    parser.add_argument("--gsap", type=Path, default=ROOT / "target/e2e/gsap.min.js")
    parser.add_argument("--ffmpeg", type=Path)
    parser.add_argument("--ffprobe", type=Path)
    parser.add_argument("--width", type=int, default=1920)
    parser.add_argument("--height", type=int, default=1080)
    parser.add_argument("--fps", type=int, default=24)
    parser.add_argument("--frames", type=int, default=36)
    parser.add_argument("--duration", type=float, default=1.5)
    parser.add_argument("--pairs", type=int, default=10)
    parser.add_argument("--timeout-ms", type=int, default=300000)
    parser.add_argument("--work-dir", type=Path, default=ROOT / "target/bench/media-binary-ab")
    parser.add_argument("--result", type=Path, default=ROOT / "docs/results/web-media-sampler-ab.json")
    return parser.parse_args()


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def default_ffmpeg() -> Path:
    bundled = ROOT / "target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe"
    return bundled if bundled.is_file() else Path("ffmpeg")


def run_render(args: argparse.Namespace, arm: str, binary: Path, page: Path, name: str) -> dict:
    output = args.work_dir / "outputs" / f"{name}.mp4"
    command = [
        str(binary), "render-web", "--input", str(page), "--output", str(output),
        "--width", str(args.width), "--height", str(args.height), "--fps", str(args.fps),
        "--frames", str(args.frames), "--workers", "1", "--ffmpeg", str(args.ffmpeg),
        "--preset", "medium", "--crf", "18",
    ]
    started = time.perf_counter()
    result = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, timeout=args.timeout_ms / 1000)
    wall_ms = round((time.perf_counter() - started) * 1000, 1)
    if result.returncode != 0:
        raise SystemExit(f"{arm}/{name} failed with exit {result.returncode}: {result.stderr}")
    if not output.is_file():
        raise SystemExit(f"{arm}/{name} did not publish an output")
    try:
        receipt = json.loads(result.stdout)
    except json.JSONDecodeError as error:
        raise SystemExit(f"{arm}/{name} did not emit a JSON receipt: {result.stdout}") from error
    decode = subprocess.run(
        [str(args.ffmpeg), "-v", "error", "-i", str(output), "-map", "0:v:0", "-map", "0:a:0", "-f", "null", "-"],
        stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True, timeout=args.timeout_ms / 1000,
    )
    if decode.returncode != 0 or decode.stderr.strip():
        raise SystemExit(f"{arm}/{name} full decode failed: {decode.stderr}")
    if receipt["frames"] != args.frames:
        raise SystemExit(f"{arm}/{name} reported {receipt['frames']} frames, expected {args.frames}")
    return {
        "arm": arm,
        "name": name,
        "wall_ms": wall_ms,
        "receipt_ms": receipt["elapsed_ms"],
        "bytes": output.stat().st_size,
        "sha256": sha256(output),
        "decoded": True,
    }


def summarize(rows: list[dict]) -> dict:
    return {
        "count": len(rows),
        "median_wall_ms": statistics.median(row["wall_ms"] for row in rows),
        "median_receipt_ms": statistics.median(row["receipt_ms"] for row in rows),
        "minimum_wall_ms": min(row["wall_ms"] for row in rows),
        "maximum_wall_ms": max(row["wall_ms"] for row in rows),
        "unique_hashes": len({row["sha256"] for row in rows}),
        "sha256": rows[0]["sha256"],
        "bytes": rows[0]["bytes"],
    }


def main() -> None:
    args = arguments()
    if min(args.width, args.height, args.fps, args.frames, args.pairs, args.timeout_ms) <= 0:
        raise SystemExit("dimensions, timing controls and pairs must be positive")
    if args.work_dir.exists():
        raise SystemExit(f"work directory already exists; use a fresh path: {args.work_dir}")
    args.baseline = args.baseline.resolve()
    args.candidate = args.candidate.resolve()
    args.fixture = args.fixture.resolve()
    args.gsap = args.gsap.resolve()
    args.ffmpeg = (args.ffmpeg or default_ffmpeg()).resolve()
    args.work_dir = args.work_dir.resolve()
    for required in (args.baseline, args.candidate, args.fixture, args.gsap, args.ffmpeg):
        if not required.exists():
            raise SystemExit(f"required input is missing: {required}")
    input_dir = args.work_dir / "input"
    shutil.copytree(args.fixture, input_dir)
    shutil.copy2(args.gsap, input_dir / "assets/gsap.min.js")
    (args.work_dir / "outputs").mkdir(parents=True)
    page = input_dir / "index.html"

    run_render(args, "baseline", args.baseline, page, "warmup-baseline")
    run_render(args, "candidate", args.candidate, page, "warmup-candidate")
    rows = []
    for pair in range(1, args.pairs + 1):
        order = (("candidate", args.candidate), ("baseline", args.baseline))
        if pair % 2 == 0:
            order = tuple(reversed(order))
        for arm, binary in order:
            rows.append(run_render(args, arm, binary, page, f"{arm}-{pair}"))

    baseline = summarize([row for row in rows if row["arm"] == "baseline"])
    candidate = summarize([row for row in rows if row["arm"] == "candidate"])
    paired_receipt = []
    paired_wall = []
    for pair in range(1, args.pairs + 1):
        old = next(row for row in rows if row["name"] == f"baseline-{pair}")
        new = next(row for row in rows if row["name"] == f"candidate-{pair}")
        paired_receipt.append(old["receipt_ms"] - new["receipt_ms"])
        paired_wall.append(old["wall_ms"] - new["wall_ms"])
    report = {
        "schema": "renderweave.media-binary-ab.v1",
        "generated_at": datetime.now(timezone.utc).isoformat(),
        "scope": "Two release binaries, one fresh-output alternating complete 1920x1080 H.264/AAC render per observation. Timings include product process startup and delivery but exclude post-measurement full decode and hashing.",
        "host": {"platform": platform.platform(), "architecture": platform.machine(), "processor": platform.processor()},
        "controls": {
            "fixture": str(args.fixture), "width": args.width, "height": args.height, "fps": args.fps,
            "frames": args.frames, "duration_seconds": args.duration, "pairs": args.pairs,
            "workers": 1, "codec": "h264/libx264", "crf": 18, "preset": "medium", "audio": "aac stereo 48000 Hz",
            "order": "candidate/baseline on odd pairs, baseline/candidate on even pairs; fresh output paths",
        },
        "binaries": {
            "baseline": {"path": str(args.baseline), "sha256": sha256(args.baseline)},
            "candidate": {"path": str(args.candidate), "sha256": sha256(args.candidate)},
        },
        "summary": {"baseline": baseline, "candidate": candidate},
        "paired_receipt_savings_ms": {
            "median": statistics.median(paired_receipt), "minimum": min(paired_receipt), "maximum": max(paired_receipt),
        },
        "paired_wall_savings_ms": {
            "median": statistics.median(paired_wall), "minimum": min(paired_wall), "maximum": max(paired_wall),
        },
        "paired_receipt_candidate_faster": sum(value > 0 for value in paired_receipt),
        "paired_wall_candidate_faster": sum(value > 0 for value in paired_wall),
        "runs": rows,
    }
    args.result.parent.mkdir(parents=True, exist_ok=True)
    args.result.write_bytes((json.dumps(report, indent=2) + "\n").encode())
    print(json.dumps({"result": str(args.result), **report["summary"], "paired_receipt_savings_ms": report["paired_receipt_savings_ms"]}, indent=2))


if __name__ == "__main__":
    main()

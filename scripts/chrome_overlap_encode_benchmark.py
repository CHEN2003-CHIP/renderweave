#!/usr/bin/env python3
"""Paired A/B benchmark for capture/segment-encode overlap in the Chrome backend."""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import statistics
import subprocess
import time

import psutil


ROOT = Path(__file__).resolve().parents[1]
DEFAULT_PROJECT = (
    ROOT
    / "target/upstream-hyperframes-b458ab3/registry/examples/path-traced-3d/index.html"
)
DEFAULT_RWEAWE = ROOT / "target/release/rweave.exe"
DEFAULT_REPORT = ROOT / "docs/results/chrome-overlap-encode-1080.json"


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def process_tree_rss_mib(pid: int) -> float:
    try:
        root = psutil.Process(pid)
        processes = [root, *root.children(recursive=True)]
    except (psutil.NoSuchProcess, psutil.AccessDenied):
        return 0.0
    total = 0
    for process in processes:
        try:
            total += process.memory_info().rss
        except (psutil.NoSuchProcess, psutil.AccessDenied):
            pass
    return total / (1024 * 1024)


def run_once(args: argparse.Namespace, arm: str, round_index: int, root: Path) -> dict:
    output = root / f"r{round_index}-{arm}.mp4"
    cache = root / f"r{round_index}-{arm}-cache"
    log = root / f"r{round_index}-{arm}.log"
    command = [
        str(args.rweave),
        "render-web",
        "--backend",
        "chrome",
        "--chrome",
        str(args.chrome),
        "--input",
        str(args.project),
        "--output",
        str(output),
        "--width",
        str(args.width),
        "--height",
        str(args.height),
        "--fps",
        str(args.fps),
        "--frames",
        str(args.frames),
        "--workers",
        str(args.workers),
        "--ffmpeg",
        str(args.ffmpeg),
        "--crf",
        str(args.crf),
        "--preset",
        args.preset,
        "--cache-dir",
        str(cache),
        "--cache-max-bytes",
        "0",
        "--chunk-frames",
        str(args.chunk_frames),
        "--encode-workers",
        str(args.encode_workers),
        "--chrome-capture-mode",
        args.capture_mode,
    ]
    if arm == "overlapped":
        command.append("--overlap-encode")
    started = time.perf_counter()
    with log.open("w", encoding="utf-8") as stream:
        process = subprocess.Popen(
            command, cwd=ROOT, stdout=stream, stderr=subprocess.STDOUT, text=True
        )
        peak = 0.0
        while process.poll() is None:
            peak = max(peak, process_tree_rss_mib(process.pid))
            if time.perf_counter() - started > args.timeout_seconds:
                process.kill()
                raise RuntimeError(f"{arm} round {round_index} exceeded timeout")
            time.sleep(0.025)
        returncode = process.wait()
    wall_ms = (time.perf_counter() - started) * 1000.0
    text = log.read_text(encoding="utf-8", errors="replace")
    if returncode != 0:
        raise RuntimeError(f"{arm} round {round_index} failed ({returncode}):\n{text}")
    receipt = json.loads(text)
    subprocess.run(
        [
            str(args.ffmpeg),
            "-v",
            "error",
            "-i",
            str(output),
            "-f",
            "null",
            "-",
        ],
        cwd=ROOT,
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
    )
    return {
        "round": round_index,
        "arm": arm,
        "wall_ms": round(wall_ms, 3),
        "sampled_peak_rss_mib": round(peak, 3),
        "output_bytes": output.stat().st_size,
        "output_sha256": sha256(output),
        "artifact": str(output.relative_to(ROOT)).replace("\\", "/"),
        "receipt": receipt,
    }


def median(runs: list[dict], arm: str, key: str) -> float:
    return statistics.median(
        run[key] if key in run else run["receipt"][key]
        for run in runs
        if run["arm"] == arm
    )


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--frames", type=int, default=180)
    parser.add_argument("--width", type=int, default=1920)
    parser.add_argument("--height", type=int, default=1080)
    parser.add_argument("--fps", type=int, default=30)
    parser.add_argument("--workers", type=int, default=2)
    parser.add_argument("--encode-workers", type=int, default=2)
    parser.add_argument("--chunk-frames", type=int, default=15)
    parser.add_argument("--crf", type=int, default=18)
    parser.add_argument("--preset", default="medium")
    parser.add_argument("--capture-mode", choices=("auto", "begin-frame", "screenshot"), default="screenshot")
    parser.add_argument("--timeout-seconds", type=int, default=180)
    parser.add_argument("--chrome", type=Path, required=True)
    parser.add_argument("--ffmpeg", type=Path, default=Path("ffmpeg"))
    parser.add_argument("--rweave", type=Path, default=DEFAULT_RWEAWE)
    parser.add_argument("--project", type=Path, default=DEFAULT_PROJECT)
    parser.add_argument("--report", type=Path, default=DEFAULT_REPORT)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("--rounds must be positive")
    for required in (args.chrome, args.rweave, args.project):
        if not required.is_file():
            parser.error(f"missing prerequisite: {required}")
    artifacts = (
        ROOT
        / "target/external-acceptance"
        / f"chrome-overlap-encode-benchmark-{time.time_ns()}"
    )
    artifacts.mkdir(parents=True)
    runs: list[dict] = []
    for round_index in range(args.rounds):
        order = ["baseline", "overlapped"]
        if round_index % 2:
            order.reverse()
        for arm in order:
            run = run_once(args, arm, round_index, artifacts)
            runs.append(run)
            print(
                f"round={round_index} arm={arm} wall={run['wall_ms']:.1f} "
                f"rss={run['sampled_peak_rss_mib']:.1f}",
                flush=True,
            )
    hashes = {run["output_sha256"] for run in runs}
    psnr_by_round = []
    for round_index in range(args.rounds):
        pair = {
            run["arm"]: run
            for run in runs
            if run["round"] == round_index
        }
        result = subprocess.run(
            [
                str(args.ffmpeg),
                "-hide_banner",
                "-i",
                str(ROOT / pair["baseline"]["artifact"]),
                "-i",
                str(ROOT / pair["overlapped"]["artifact"]),
                "-lavfi",
                "psnr",
                "-f",
                "null",
                "-",
            ],
            cwd=ROOT,
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
        )
        match = re.search(r"average:([0-9.]+|inf)", result.stderr)
        if match is None:
            raise RuntimeError(f"cannot parse PSNR for round {round_index}")
        psnr = 100.0 if match.group(1) == "inf" else float(match.group(1))
        psnr_by_round.append(round(psnr, 6))
    minimum_psnr = min(psnr_by_round)
    if minimum_psnr < 45.0:
        raise RuntimeError(
            f"overlapped output fell below 45 dB PSNR: {minimum_psnr:.6f} dB"
        )
    baseline_wall = median(runs, "baseline", "wall_ms")
    overlap_wall = median(runs, "overlapped", "wall_ms")
    report = {
        "schema": "renderweave.chrome-overlap-encode-benchmark.v1",
        "result": "passed",
        "controls": {
            "rounds": args.rounds,
            "order": "alternating baseline/overlapped",
            "fresh_cache_each_run": True,
            "project": str(args.project.relative_to(ROOT)).replace("\\", "/"),
            "width": args.width,
            "height": args.height,
            "fps": args.fps,
            "frames": args.frames,
            "capture_workers": args.workers,
            "capture_mode": args.capture_mode,
            "chunk_frames": args.chunk_frames,
            "encode_workers": args.encode_workers,
            "crf": args.crf,
            "preset": args.preset,
        },
        "executables": {
            "rweave": {"path": str(args.rweave), "sha256": sha256(args.rweave)},
            "chrome": {"path": str(args.chrome), "sha256": sha256(args.chrome)},
        },
        "summary": {
            arm: {
                "wall_ms_median": round(median(runs, arm, "wall_ms"), 3),
                "sampled_peak_rss_mib_median": round(
                    median(runs, arm, "sampled_peak_rss_mib"), 3
                ),
                "receipt_elapsed_ms_median": round(
                    median(runs, arm, "elapsed_ms"), 3
                ),
                "capture_wall_ms_median": round(
                    median(runs, arm, "capture_wall_ms"), 3
                ),
                "encode_phase_ms_median": round(
                    median(runs, arm, "encode_phase_ms"), 3
                ),
                "encode_work_ms_median": round(
                    median(runs, arm, "encode_work_ms"), 3
                ),
                "output_bytes_median": round(
                    statistics.median(
                        run["output_bytes"] for run in runs if run["arm"] == arm
                    )
                ),
            }
            for arm in ("baseline", "overlapped")
        },
        "comparison": {
            "wall_speedup": round(baseline_wall / overlap_wall, 4),
            "wall_reduction_percent": round(
                (1.0 - overlap_wall / baseline_wall) * 100.0, 3
            ),
            "all_decoded": True,
            "all_output_hashes_identical": len(hashes) == 1,
            "output_sha256_values": sorted(hashes),
            "quality_gate": "paired decoded PSNR >= 45 dB",
            "decoded_psnr_db_by_round": psnr_by_round,
            "minimum_decoded_psnr_db": minimum_psnr,
        },
        "runs": runs,
    }
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report["summary"], indent=2))
    print(json.dumps(report["comparison"], indent=2))
    print(f"report={args.report}")


if __name__ == "__main__":
    main()

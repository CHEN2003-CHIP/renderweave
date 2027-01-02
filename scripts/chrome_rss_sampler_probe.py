#!/usr/bin/env python3
"""Cross-check the Chrome renderer's in-process process-tree RSS observation."""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import time

import psutil


ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "fixtures/web/chrome-backend-seek.html"
REPORT = ROOT / "docs/results/chrome-rss-sampler.json"


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def sample_tree(pid: int) -> tuple[int, int]:
    try:
        root = psutil.Process(pid)
        processes = [root, *root.children(recursive=True)]
    except (psutil.NoSuchProcess, psutil.AccessDenied):
        return 0, 0
    rss = 0
    count = 0
    for process in processes:
        try:
            rss += process.memory_info().rss
            count += 1
        except (psutil.NoSuchProcess, psutil.AccessDenied):
            continue
    return rss, count


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", type=Path, default=ROOT / "target/release/rweave.exe")
    parser.add_argument("--chrome", type=Path, required=True)
    parser.add_argument("--report", type=Path, default=REPORT)
    args = parser.parse_args()
    for required in (args.cli, args.chrome, FIXTURE):
        if not required.is_file():
            parser.error(f"missing prerequisite: {required}")
    artifacts = ROOT / "target/external-acceptance" / f"rss-sampler-probe-{time.time_ns()}"
    artifacts.mkdir(parents=True)
    output = artifacts / "probe.mp4"
    command = [
        str(args.cli.resolve()), "render-web", "--backend", "chrome", "--chrome", str(args.chrome.resolve()),
        "--input", str(FIXTURE), "--output", str(output.resolve()), "--width", "32", "--height", "24",
        "--fps", "30", "--frames", "180", "--workers", "1", "--cache-dir", str((artifacts / "cache").resolve()),
        "--cache-max-bytes", "0", "--chunk-frames", "15", "--encode-workers", "1",
        "--worker-policy", "evidence-auto", "--memory-budget-mb", "2048", "--chrome-capture-mode", "screenshot",
    ]
    started = time.perf_counter()
    process = subprocess.Popen(command, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    peak_bytes = 0
    peak_count = 0
    max_count = 0
    samples = 0
    while process.poll() is None:
        rss, count = sample_tree(process.pid)
        samples += 1
        if rss > peak_bytes:
            peak_bytes, peak_count = rss, count
        max_count = max(max_count, count)
        if time.perf_counter() - started > 180:
            process.kill()
            raise RuntimeError("Chrome RSS sampler probe exceeded 180 seconds")
        time.sleep(0.025)
    stdout, stderr = process.communicate()
    if process.returncode != 0:
        raise RuntimeError(f"render failed: {stderr}\n{stdout}")
    receipt = json.loads(stdout)
    internal = receipt.get("peak_process_tree_rss_bytes")
    if not isinstance(internal, int) or internal <= 0:
        raise RuntimeError("renderer did not report a positive in-process RSS peak")
    tolerance = max(64 * 1024 * 1024, int(peak_bytes * 0.15))
    difference = internal - peak_bytes
    consistent = abs(difference) <= tolerance
    report = {
        "schema": "renderweave.chrome-rss-sampler-probe.v1",
        "result": "passed" if consistent else "failed",
        "cli_sha256": sha256(args.cli),
        "chrome_sha256": sha256(args.chrome),
        "controls": {"width": 32, "height": 24, "frames": 180, "chunk_frames": 15, "sampling_ms": 25},
        "external_psutil": {
            "peak_process_tree_rss_bytes": peak_bytes,
            "peak_process_tree_rss_mib": round(peak_bytes / (1024 * 1024), 3),
            "process_count_at_peak": peak_count,
            "maximum_observed_process_count": max_count,
            "successful_samples": samples,
        },
        "renderer_receipt": {
            "peak_process_tree_rss_bytes": internal,
            "peak_process_tree_rss_mib": receipt["peak_process_tree_rss_mib"],
            "process_count_at_peak": receipt["peak_process_tree_process_count"],
            "successful_samples": receipt["memory_samples"],
            "elapsed_ms": receipt["elapsed_ms"],
            "overlap_encode": receipt["overlap_encode"],
            "encode_work_ms": receipt["encode_work_ms"],
        },
        "comparison": {
            "internal_minus_external_bytes": difference,
            "allowed_abs_difference_bytes": tolerance,
            "consistent": consistent,
        },
    }
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))
    if not consistent:
        raise SystemExit(1)


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Controlled benchmark for concurrent content-addressed segment encoding."""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import shutil
import statistics
import subprocess
import time

import psutil


ROOT = Path(__file__).resolve().parents[1]
PROJECT = ROOT / "target/upstream-hyperframes-b458ab3/registry/examples/path-traced-3d"
HYPERFRAMES = ROOT / "target/tools/npm-cache/_npx/5755502c08473b0d/node_modules/hyperframes/bin/hyperframes.mjs"
RWEAWE = ROOT / "target/release/rweave.exe"
ARTIFACTS = ROOT / "target/external-acceptance/chrome-segment-encode-benchmark"
REPORT = ROOT / "docs/results/chrome-segment-encode-workers-1080.json"
WIDTH = 1920
HEIGHT = 1080
FPS = 30
FRAMES = 90
CHUNK = 15


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def chrome_path() -> Path:
    output = subprocess.check_output(
        ["node", str(HYPERFRAMES), "browser", "path"], cwd=ROOT, text=True
    ).strip()
    path = Path(output.splitlines()[-1])
    if not path.is_file():
        raise RuntimeError(f"browser unavailable: {path}")
    return path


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


def run_once(chrome: Path, encode_workers: int, round_index: int) -> dict[str, object]:
    output = ARTIFACTS / f"w{encode_workers}-r{round_index}.mp4"
    cache = ARTIFACTS / f"w{encode_workers}-r{round_index}-cache"
    log = ARTIFACTS / f"w{encode_workers}-r{round_index}.log"
    command = [
        str(RWEAWE),
        "render-web",
        "--backend",
        "chrome",
        "--chrome",
        str(chrome),
        "--input",
        str(PROJECT / "index.html"),
        "--output",
        str(output),
        "--width",
        str(WIDTH),
        "--height",
        str(HEIGHT),
        "--fps",
        str(FPS),
        "--frames",
        str(FRAMES),
        "--workers",
        "2",
        "--crf",
        "18",
        "--preset",
        "medium",
        "--cache-dir",
        str(cache),
        "--chunk-frames",
        str(CHUNK),
        "--encode-workers",
        str(encode_workers),
    ]
    started = time.perf_counter()
    with log.open("w", encoding="utf-8") as stream:
        process = subprocess.Popen(command, cwd=ROOT, stdout=stream, stderr=subprocess.STDOUT)
        peak = 0.0
        while process.poll() is None:
            peak = max(peak, process_tree_rss_mib(process.pid))
            if time.perf_counter() - started > 180:
                process.kill()
                raise RuntimeError("segment encode run exceeded 180 seconds")
            time.sleep(0.025)
        returncode = process.wait()
    wall_ms = (time.perf_counter() - started) * 1000.0
    if returncode != 0:
        raise RuntimeError(f"render failed:\n{log.read_text(encoding='utf-8', errors='replace')}")
    receipt = json.loads(log.read_text(encoding="utf-8"))
    return {
        "encode_workers": encode_workers,
        "round": round_index,
        "wall_ms": wall_ms,
        "sampled_peak_rss_mib": peak,
        "bytes": output.stat().st_size,
        "sha256": sha256(output),
        "receipt": receipt,
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--rounds", type=int, default=3)
    args = parser.parse_args()
    if args.rounds <= 0:
        parser.error("--rounds must be positive")
    if ARTIFACTS.exists():
        shutil.rmtree(ARTIFACTS)
    ARTIFACTS.mkdir(parents=True)
    chrome = chrome_path()
    runs: list[dict[str, object]] = []
    for round_index in range(args.rounds):
        order = [1, 2, 4]
        if round_index % 2:
            order.reverse()
        for encode_workers in order:
            run = run_once(chrome, encode_workers, round_index)
            runs.append(run)
            print(
                f"round={round_index} encode_workers={encode_workers} "
                f"wall={run['wall_ms']:.1f} rss={run['sampled_peak_rss_mib']:.1f}",
                flush=True,
            )
    summary: dict[str, object] = {}
    for count in (1, 2, 4):
        selected = [run for run in runs if run["encode_workers"] == count]
        summary[str(count)] = {
            "wall_ms_runs": [round(run["wall_ms"], 3) for run in selected],
            "wall_ms_median": round(statistics.median(run["wall_ms"] for run in selected), 3),
            "sampled_peak_rss_mib_median": round(
                statistics.median(run["sampled_peak_rss_mib"] for run in selected), 3
            ),
            "bytes": selected[0]["bytes"],
            "sha256": selected[0]["sha256"],
            "encode_phase_ms_runs": [run["receipt"]["encode_phase_ms"] for run in selected],
            "segments_created": selected[0]["receipt"]["segments_created"],
        }
    hashes = {value["sha256"] for value in summary.values()}
    if len(hashes) != 1:
        raise RuntimeError("concurrent segment counts produced different outputs")
    baseline = summary["1"]["wall_ms_median"]
    for count in (2, 4):
        summary[str(count)]["speedup_vs_1"] = round(baseline / summary[str(count)]["wall_ms_median"], 4)
    report = {
        "schema": "renderweave.chrome-segment-encode-workers-benchmark.v1",
        "result": "passed",
        "scope": {
            "width": WIDTH,
            "height": HEIGHT,
            "fps": FPS,
            "frames": FRAMES,
            "chunk_frames": CHUNK,
            "capture_workers": 2,
            "rounds": args.rounds,
        },
        "inputs": {
            "rweave_binary_sha256": sha256(RWEAWE),
            "browser_sha256": sha256(chrome),
            "project_entry_sha256": sha256(PROJECT / "index.html"),
        },
        "summary": summary,
        "runs": runs,
        "limits": [
            "All runs start with fresh segment and PNG caches, so capture cost is shared equally but wall time includes capture.",
            "This benchmark measures three encoder counts on one 1080p project and one host; it does not establish a universal worker-count rule.",
        ],
    }
    REPORT.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()

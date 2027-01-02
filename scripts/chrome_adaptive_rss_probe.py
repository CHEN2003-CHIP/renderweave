#!/usr/bin/env python3
"""Verify RSS-driven runtime capture downshift preserves the rendered output."""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import time


ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "fixtures/web/chrome-backend-seek.html"
REPORT = ROOT / "docs/results/chrome-adaptive-rss.json"


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def run(cli: Path, chrome: Path, root: Path, arm: str) -> dict[str, object]:
    output = root / f"{arm}.mp4"
    command = [
        str(cli), "render-web", "--backend", "chrome", "--chrome", str(chrome), "--input", str(FIXTURE),
        "--output", str(output), "--width", "64", "--height", "36", "--fps", "30", "--frames", "180",
        "--workers", "2", "--cache-dir", str(root / f"{arm}-cache"), "--cache-max-bytes", "0",
        "--chunk-frames", "15", "--encode-workers", "2", "--chrome-capture-mode", "screenshot",
    ]
    if arm == "adaptive":
        command += ["--rss-high-water-mb", "1"]
    started = time.perf_counter()
    completed = subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, timeout=180)
    receipt = json.loads(completed.stdout)
    return {
        "arm": arm,
        "wall_ms": round((time.perf_counter() - started) * 1000.0, 3),
        "output_bytes": output.stat().st_size,
        "output_sha256": sha256(output),
        "receipt": receipt,
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", type=Path, default=ROOT / "target/release/rweave.exe")
    parser.add_argument("--chrome", type=Path, required=True)
    parser.add_argument("--report", type=Path, default=REPORT)
    args = parser.parse_args()
    for required in (args.cli, args.chrome, FIXTURE):
        if not required.is_file():
            parser.error(f"missing prerequisite: {required}")
    artifacts = ROOT / "target/external-acceptance" / f"adaptive-rss-{time.time_ns()}"
    artifacts.mkdir(parents=True)
    baseline = run(args.cli.resolve(), args.chrome.resolve(), artifacts, "baseline")
    adaptive = run(args.cli.resolve(), args.chrome.resolve(), artifacts, "adaptive")
    receipt = adaptive["receipt"]
    downshifted = (
        receipt.get("rss_downshift_count", 0) >= 1
        and receipt.get("minimum_active_capture_workers") == 1
        and receipt.get("rss_encode_downshift_count", 0) >= 1
        and receipt.get("minimum_active_encode_workers") == 1
        and receipt.get("rss_high_water_bytes") == 1024 * 1024
    )
    identical = baseline["output_sha256"] == adaptive["output_sha256"]
    report = {
        "schema": "renderweave.chrome-adaptive-rss-probe.v1",
        "result": "passed" if downshifted and identical else "failed",
        "cli_sha256": sha256(args.cli.resolve()),
        "chrome_sha256": sha256(args.chrome.resolve()),
        "controls": {
            "width": 64, "height": 36, "fps": 30, "frames": 180, "capture_workers": 2,
            "chunk_frames": 15, "encode_workers": 2, "adaptive_high_water_bytes": 1024 * 1024,
        },
        "baseline": baseline,
        "adaptive": adaptive,
        "checks": {"downshift_observed": downshifted, "outputs_identical": identical},
    }
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"result": report["result"], "baseline": baseline["wall_ms"], "adaptive": adaptive["wall_ms"], "receipt": receipt, "checks": report["checks"]}, indent=2))
    if report["result"] != "passed":
        raise SystemExit(1)


if __name__ == "__main__":
    main()

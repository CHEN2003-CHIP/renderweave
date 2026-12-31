#!/usr/bin/env python3
"""Render fixed Canvas fixtures in Rust and installed Chrome, then compare RGB output."""

from __future__ import annotations

import argparse
import json
import math
import subprocess
import time
from pathlib import Path

import numpy as np
from PIL import Image


FIXTURES = {
    "radial-roundrect": "canvas-ring-rounded.js",
    "conic-gradient": "canvas-conic-gradient.js",
    "offcenter-radial": "canvas-radial-offcenter.js",
    "shadows": "canvas-shadow-blur.js",
    "filters": "canvas-filter.js",
    "drop-shadow": "canvas-filter-drop-shadow.js",
    "arabic-shaping": "canvas-arabic-shaping.js",
}
SIZE = 96
SECONDS = 0.1
CHROME_FLAGS = (
    "--headless=new",
    "--no-sandbox",
    "--disable-gpu",
    "--hide-scrollbars",
    "--force-device-scale-factor=1",
    "--window-size=96,96",
    "--run-all-compositor-stages-before-draw",
    "--no-first-run",
    "--disable-background-networking",
)


def parse_arguments() -> argparse.Namespace:
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", default="target/release/rw-web-three-bench.exe")
    parser.add_argument("--three", default="target/e2e/three/package/build/three.module.js")
    parser.add_argument(
        "--chrome", default="C:/Program Files/Google/Chrome/Application/chrome.exe"
    )
    parser.add_argument("--out", default="target/oracle/suite")
    parser.add_argument("--result", default="docs/results/canvas-oracle-suite.json")
    return parser.parse_args()


def chrome_html(root: Path, fixture: Path) -> str:
    source = fixture.read_text(encoding="utf-8")
    return (
        "<!doctype html><html><head><style>"
        "html,body{margin:0;width:100%;height:100%;overflow:hidden;background:#08121c}"
        "canvas{display:block;width:96px;height:96px}"
        "</style></head><body><canvas id='stage'></canvas>"
        f"<script>{source}</script>"
        "<script>setupThreeBench(null,document.getElementById('stage'),96,96)(0.1);</script>"
        "</body></html>"
    )


def wait_for_screenshot(path: Path, process: subprocess.Popen[bytes]) -> None:
    deadline = time.monotonic() + 15.0
    last_size = -1
    stable = 0
    while time.monotonic() < deadline:
        if path.exists():
            size = path.stat().st_size
            stable = stable + 1 if size == last_size and size > 0 else 0
            last_size = size
            if stable >= 2:
                return
        if process.poll() not in (None, 0) and not path.exists():
            raise RuntimeError(f"Chrome exited with {process.returncode}")
        time.sleep(0.15)
    raise RuntimeError(f"Chrome did not publish screenshot: {path}")


def compare(rust: Path, chrome: Path) -> dict[str, float | int]:
    left = np.asarray(Image.open(rust).convert("RGB"), dtype=np.int16)
    right = np.asarray(Image.open(chrome).convert("RGB"), dtype=np.int16)
    if left.shape != (SIZE, SIZE, 3) or right.shape != (SIZE, SIZE, 3):
        raise RuntimeError(f"unexpected dimensions: {left.shape}, {right.shape}")
    difference = np.abs(left - right)
    mse = float(np.mean(difference.astype(np.float64) ** 2))
    return {
        "channels": int(difference.size),
        "squared_error_sum": int(np.sum(difference.astype(np.int64) ** 2)),
        "absolute_error_sum": int(np.sum(difference)),
        "mse": mse,
        "psnr_db": 10.0 * math.log10(255.0 * 255.0 / mse) if mse else float("inf"),
        "mean_absolute_channel_difference": float(np.mean(difference)),
        "maximum_channel_difference": int(np.max(difference)),
        "channels_over_four_levels": int(np.sum(difference > 4)),
        "channels_over_sixteen_levels": int(np.sum(difference > 16)),
    }


def main() -> None:
    arguments = parse_arguments()
    root = Path(__file__).resolve().parents[1]
    executable = (root / arguments.exe).resolve()
    three = (root / arguments.three).resolve()
    chrome = Path(arguments.chrome).resolve()
    output = (root / arguments.out).resolve()
    result_path = (root / arguments.result).resolve()
    for required in (executable, three, chrome):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")
    output.mkdir(parents=True, exist_ok=True)
    cases = []
    for name, filename in FIXTURES.items():
        fixture = root / "fixtures" / "web" / filename
        case_output = output / name
        rust_output = case_output / "rust"
        rust_output.mkdir(parents=True, exist_ok=True)
        executed = subprocess.run(
            [
                str(executable),
                str(three),
                str(fixture),
                str(SIZE),
                str(SIZE),
                "2",
                "10",
                str(rust_output),
            ],
            check=True,
            capture_output=True,
            text=True,
        )
        rust_metrics = json.loads(executed.stdout.strip().splitlines()[-1])
        page = case_output / "page.html"
        screenshot = case_output / "chrome.png"
        if screenshot.exists():
            screenshot.unlink()
        page.write_text(chrome_html(root, fixture), encoding="utf-8")
        process = subprocess.Popen(
            [
                str(chrome),
                *CHROME_FLAGS,
                f"--user-data-dir={case_output / 'profile'}",
                f"--screenshot={screenshot}",
                page.as_uri(),
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        wait_for_screenshot(screenshot, process)
        if process.poll() is None:
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.terminate()
        metrics = compare(rust_output / "frame-0001.ppm", screenshot)
        cases.append(
            {
                "name": name,
                "fixture": f"fixtures/web/{filename}",
                "rust_pixel_hash_fnv64": rust_metrics["pixel_hash_fnv64"],
                **metrics,
            }
        )
        print(
            f"{name}: PSNR {metrics['psnr_db']:.3f} dB, "
            f"max {metrics['maximum_channel_difference']}"
        )
    channels = sum(case["channels"] for case in cases)
    squared_error = sum(case["squared_error_sum"] for case in cases)
    absolute_error = sum(case["absolute_error_sum"] for case in cases)
    aggregate_mse = squared_error / channels
    summary = {
        "suite": "renderweave-canvas-chrome-oracle-v1",
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "chrome": chrome.as_posix(),
        "chrome_flags": list(CHROME_FLAGS),
        "fixture_size": SIZE,
        "seconds": SECONDS,
        "cases": cases,
        "aggregate": {
            "cases": len(cases),
            "channels": channels,
            "mse": aggregate_mse,
            "psnr_db": 10.0 * math.log10(255.0 * 255.0 / aggregate_mse),
            "mean_absolute_channel_difference": absolute_error / channels,
            "maximum_channel_difference": max(
                case["maximum_channel_difference"] for case in cases
            ),
            "minimum_case_psnr_db": min(case["psnr_db"] for case in cases),
            "boundary": (
                "Channel-weighted aggregate of fixed 96x96 fixtures; not a timing, "
                "arbitrary-site or byte-identity claim"
            ),
        },
    }
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    print(
        f"aggregate: {summary['aggregate']['psnr_db']:.3f} dB across "
        f"{len(cases)} fixtures"
    )


if __name__ == "__main__":
    main()

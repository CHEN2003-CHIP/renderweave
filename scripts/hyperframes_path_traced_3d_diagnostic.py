#!/usr/bin/env python3
"""Reproduce the bounded path-traced-3d diagnostic without claiming acceptance."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

import numpy as np
from PIL import Image


ROOT = Path(__file__).resolve().parents[1]
PROJECT = ROOT / "target/upstream-hyperframes-b458ab3/registry/examples/path-traced-3d"
HYPERFRAMES = ROOT / "target/tools/npm-cache/_npx/5755502c08473b0d/node_modules/hyperframes/bin/hyperframes.mjs"
RWEAWE = ROOT / "target/debug/rweave.exe"
ARTIFACTS = ROOT / "target/external-acceptance/path-traced-3d-diagnostic"
REPORT = ROOT / "docs/results/hyperframes-path-traced-3d-diagnostic.json"
UPSTREAM_BUNDLE_SHA256 = "a247cb7f88eff8b1d423a2892e5ca27c7d03d83939fe0ca6fa9a11c7f9f21fc9"


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def debug_project() -> Path:
    source = (PROJECT / "index.html").read_text(encoding="utf-8")
    replacements = {
        "width=1920, height=1080": "width=192, height=108",
        "width: 1920px;": "width: 192px;",
        "height: 1080px;": "height: 108px;",
        'data-width="1920"': 'data-width="192"',
        'data-height="1080"': 'data-height="108"',
    }
    for old, new in replacements.items():
        if old not in source:
            raise RuntimeError(f"upstream layout changed; missing {old!r}")
        source = source.replace(old, new)
    # It lives beside the upstream entry so the project's relative ES module imports stay intact.
    target = PROJECT / ".rw-debug-index.html"
    target.write_text(source, encoding="utf-8")
    return target


def run(command: list[str], *, env: dict[str, str] | None = None, cwd: Path = ROOT) -> subprocess.CompletedProcess[str]:
    result = subprocess.run(command, cwd=cwd, env=env, text=True, capture_output=True, check=False)
    if result.returncode != 0:
        sys.stderr.write(result.stdout)
        sys.stderr.write(result.stderr)
        raise RuntimeError(f"command failed with exit {result.returncode}: {' '.join(command)}")
    return result


def render(measure_only: bool) -> tuple[Path, Path, dict[str, object], str, str]:
    ARTIFACTS.mkdir(parents=True, exist_ok=True)
    debug = PROJECT / ".rw-debug-index.html"
    rw_png = ARTIFACTS / "renderweave-192x108.png"
    rw_log = ARTIFACTS / "renderweave.log"
    hf_dir = ARTIFACTS / "hyperframes-1920x1080"
    hf_log = ARTIFACTS / "hyperframes.log"
    if not measure_only:
        debug = debug_project()
        environment = os.environ.copy()
        environment["RW_GPU_FRAGMENTS"] = "1"
        rw = run([
            str(RWEAWE), "render-web-preview", "--input", str(debug), "--output", str(rw_png),
            "--width", "192", "--height", "108", "--time", "0",
        ], env=environment)
        rw_log.write_text(rw.stdout + rw.stderr, encoding="utf-8")
        hf_dir.mkdir(parents=True, exist_ok=True)
        hf = run([
            "node", str(HYPERFRAMES), "render", "--format", "png-sequence", "--start", "0",
            "--end", "0.1001", "--fps", "10", "--workers", "1", "--no-browser-gpu",
            "--no-wait", "--output", str(hf_dir), str(PROJECT),
        ])
        hf_log.write_text(hf.stdout + hf.stderr, encoding="utf-8")
    else:
        rw_log = ROOT / "target/external-acceptance/path-debug-gpu.log"
        hf_log = ROOT / "target/external-acceptance/hf-path-raster-0.log"
        rw_png = ROOT / "target/external-acceptance/path-debug-gpu.png"
        debug = PROJECT / ".rw-debug-index.html"
    hf_png = next(hf_dir.glob("frame_*.png"), ROOT / "target/external-acceptance/hf-path-raster-0/frame_000001.png")
    # `render-web-preview` emits one pretty JSON object after the redirect log.
    rw_text = rw_log.read_text(encoding="utf-8", errors="replace")
    match = re.search(r"(?m)^\{\s*$", rw_text)
    if not match:
        raise RuntimeError("render-web-preview did not emit its JSON receipt")
    parsed = json.loads(rw_text[match.start():])
    return rw_png, hf_png, parsed, rw_log.read_text(encoding="utf-8", errors="replace"), hf_log.read_text(encoding="utf-8", errors="replace")


def measure(rw_png: Path, hf_png: Path, rw_log: str, hf_log: str) -> dict[str, object]:
    rw_image = Image.open(rw_png).convert("RGB")
    hf_image = Image.open(hf_png).convert("RGB")
    resampling = getattr(Image, "Resampling", Image).LANCZOS
    reference_small = hf_image.resize(rw_image.size, resampling)
    actual = np.asarray(rw_image, dtype=np.float32)
    reference = np.asarray(reference_small, dtype=np.float32)
    difference = actual - reference
    mse = float(np.mean(difference * difference))
    psnr = float(10.0 * np.log10(255.0 * 255.0 / mse)) if mse else None
    background = np.array([14, 17, 21], dtype=np.float32)
    foreground = lambda image: float(np.mean(np.max(np.abs(image - background), axis=2) > 6) * 100.0)
    elapsed_match = re.search(r"rendered in ([0-9.]+)s", hf_log)
    return {
        "renderweave": {
            "dimensions": list(rw_image.size),
            "sha256": sha256(rw_png),
            "psnr_vs_downsampled_hyperframes_db": psnr,
            "mean_absolute_rgb_difference": float(np.mean(np.abs(difference))),
            "non_background_pixels_percent": foreground(actual),
        },
        "hyperframes": {
            "dimensions": list(hf_image.size),
            "sha256": sha256(hf_png),
            "non_background_pixels_percent": foreground(reference),
            "reported_render_seconds_in_log": float(elapsed_match.group(1)) if elapsed_match else None,
        },
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--measure-only", action="store_true", help="reuse the pinned artifacts already under target/external-acceptance")
    args = parser.parse_args()
    bundle = PROJECT / "assets/vendor/three-path-tracer.min.js"
    if sha256(bundle) != UPSTREAM_BUNDLE_SHA256:
        raise RuntimeError("three-path-tracer bundle is not the pinned upstream asset")
    rw_png, hf_png, receipt, rw_log, hf_log = render(args.measure_only)
    report = {
        "schema": "renderweave.hyperframes-path-traced-3d-diagnostic.v1",
        "upstream_commit": "b458ab34d1acc6dd497383ac9dd2ccfca9172247",
        "official_project_passed": False,
        "official_coverage": "8/9",
        "status": "visible-derived-frame-quality-and-performance-gates-failed",
        "variables": {
            "derived_project_changes": ["1920x1080 -> 192x108 viewport", "root data-width -> 192", "root data-height -> 108"],
            "renderweave_backend_env": {"RW_GPU_FRAGMENTS": "1"},
            "hyperframes_command": "render --format png-sequence --start 0 --end 0.1001 --fps 10 --workers 1 --no-browser-gpu --no-wait",
        },
        "inputs": {
            "three_path_tracer_bundle_sha256": sha256(bundle),
            "rweave_binary_sha256": sha256(RWEAWE),
        },
        "receipt": receipt,
        "measurements": measure(rw_png, hf_png, rw_log, hf_log),
        "limits": [
            "RenderWeave used a derived 192x108 viewport; HyperFrames used the original 1920x1080 project.",
            "The diagnostic proves visible output, not official-project acceptance, PBR equivalence or a controlled benchmark.",
            "The unmodified 1920x1080 RenderWeave attempt was manually stopped after more than six minutes and produced no frame.",
            "No audio or path-renderer opt-in mode was validated.",
        ],
    }
    REPORT.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()

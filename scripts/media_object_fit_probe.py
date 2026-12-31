#!/usr/bin/env python3
"""Compare Rust and Chrome object-fit/object-position rendering for image/video."""

from __future__ import annotations

import argparse
import json
import math
import os
import subprocess
import time
from pathlib import Path

import numpy as np
from PIL import Image


PAGE = """<!doctype html><html><head><style>
html,body{margin:0;width:100%;height:100%;background:#000;overflow:hidden}
*{box-sizing:border-box}
.cell{position:absolute;top:0;width:60px;height:60px;display:block;background:#000}
.fill{left:0;object-fit:fill}.contain{left:60px;object-fit:contain}
.cover{left:120px;object-fit:cover;object-position:left top}
.cover-right{left:180px;object-fit:cover;object-position:right bottom}
.none{left:240px;object-fit:none;object-position:left top}
.scale-down{left:300px;object-fit:scale-down}.img{left:360px;object-fit:contain}
</style></head><body>
<video class="cell fill" src="source.mp4" muted autoplay></video>
<video class="cell contain" src="source.mp4" muted autoplay></video>
<video class="cell cover" src="source.mp4" muted autoplay></video>
<video class="cell cover-right" src="source.mp4" muted autoplay></video>
<video class="cell none" src="source.mp4" muted autoplay></video>
<video class="cell scale-down" src="source.mp4" muted autoplay></video>
<img class="cell img" src="source.png"></body></html>"""

NAMES = ["fill", "contain", "cover-left", "cover-right", "none", "scale-down", "image-contain"]


def color_name(rgb: list[int]) -> str:
    r, g, b = rgb
    if max(rgb) < 20:
        return "black"
    if r > 160 and g < 130 and b < 130:
        return "red"
    if g > 140 and r < 110 and b < 140:
        return "green"
    if b > 150 and r < 140 and g < 150:
        return "blue"
    if r > 160 and g > 140 and b < 100:
        return "yellow"
    return "mixed"


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument(
        "--chrome", default="C:/Program Files/Google/Chrome/Application/chrome.exe"
    )
    parser.add_argument("--output-dir", default="target/evidence/object-fit")
    parser.add_argument("--result", default="docs/results/media-object-fit.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    ffmpeg = (root / arguments.ffmpeg).resolve()
    chrome = Path(arguments.chrome).resolve()
    output_dir = (root / arguments.output_dir).resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    for required in (cli, ffmpeg, chrome):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")

    image = Image.new("RGB", (64, 36))
    pixels = image.load()
    colors = ((239, 68, 68), (34, 197, 94), (37, 99, 235), (250, 204, 21))
    for y in range(36):
        for x in range(64):
            pixels[x, y] = colors[(2 if y >= 18 else 0) + (1 if x >= 32 else 0)]
    image.save(output_dir / "source.png")
    subprocess.run(
        [
            str(ffmpeg), "-hide_banner", "-loglevel", "error", "-y", "-loop", "1",
            "-i", str(output_dir / "source.png"), "-t", "1", "-r", "10", "-c:v",
            "libx264", "-preset", "ultrafast", "-crf", "10", "-g", "1",
            "-pix_fmt", "yuv420p", str(output_dir / "source.mp4"),
        ],
        check=True,
        timeout=30,
    )
    page = output_dir / "page.html"
    page.write_text(PAGE, encoding="utf-8")
    environment = os.environ.copy()
    environment["RW_FFMPEG"] = str(ffmpeg)
    rust_output = output_dir / "rust.png"
    started = time.perf_counter()
    receipt = json.loads(
        subprocess.run(
            [
                str(cli), "render-web-preview", "--input", str(page), "--output",
                str(rust_output), "--width", "420", "--height", "60", "--time", "0.2",
            ],
            check=True,
            capture_output=True,
            text=True,
            env=environment,
            timeout=30,
        ).stdout
    )
    wall_ms = (time.perf_counter() - started) * 1000
    chrome_output = output_dir / "chrome.png"
    chrome_output.unlink(missing_ok=True)
    subprocess.run(
        [
            str(chrome), "--headless=new", "--no-sandbox", "--disable-gpu",
            "--autoplay-policy=no-user-gesture-required", "--hide-scrollbars",
            "--force-device-scale-factor=1", "--window-size=420,60",
            "--run-all-compositor-stages-before-draw", "--virtual-time-budget=2000",
            "--no-first-run", "--disable-background-networking",
            f"--user-data-dir={output_dir / 'chrome-profile'}",
            f"--screenshot={chrome_output}", page.as_uri(),
        ],
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        timeout=30,
    )
    rust = np.asarray(Image.open(rust_output).convert("RGB"))
    browser = np.asarray(Image.open(chrome_output).convert("RGB"))
    if rust.shape != (60, 420, 3) or browser.shape != rust.shape:
        raise RuntimeError(f"unexpected image shapes: {rust.shape}, {browser.shape}")
    differences = np.abs(rust.astype(np.int16) - browser.astype(np.int16))
    mse = float(np.mean(differences.astype(np.float64) ** 2))

    cells = {}
    expected_corners = {
        "fill": ["red", "green", "blue", "yellow"],
        "contain": ["black", "black", "blue", "yellow"],
        "cover-left": ["red", "green", "blue", "yellow"],
        "cover-right": ["red", "green", "blue", "yellow"],
        "none": ["red", "green", "black", "black"],
        "scale-down": ["black", "black", "blue", "yellow"],
        "image-contain": ["black", "black", "blue", "yellow"],
    }
    for index, (name, expected) in enumerate(expected_corners.items()):
        cell = rust[:, index * 60 : (index + 1) * 60]
        samples = [cell[5, 5], cell[5, 55], cell[40, 5], cell[40, 55]]
        observed = [color_name(sample.tolist()) for sample in samples]
        if observed != expected:
            raise RuntimeError(f"{name} samples {observed}, expected {expected}")
        mask = np.any(cell > 15, axis=2)
        ys, xs = np.nonzero(mask)
        cells[name] = {
            "corner_classes": observed,
            "painted_bbox": [int(xs.min()), int(ys.min()), int(xs.max()), int(ys.max())],
            "mean_abs_error_vs_chrome": float(np.mean(differences[:, index * 60 : (index + 1) * 60])),
        }
    if color_name(rust[10, 120 + 28].tolist()) != "red" or color_name(rust[10, 180 + 32].tolist()) != "green":
        raise RuntimeError("cover object-position did not swap the visible horizontal crop")

    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "width": 420,
        "height": 60,
        "source_size": [64, 36],
        "container_size": [60, 60],
        "cells": cells,
        "rust_vs_chrome": {
            "channels": int(differences.size),
            "psnr_db": 10.0 * math.log10(255.0**2 / mse),
            "mean_absolute_channel_difference": float(np.mean(differences)),
            "maximum_channel_difference": int(np.max(differences)),
        },
        "receipt": receipt,
        "external_wall_ms": wall_ms,
        "boundary": "One quadrant image plus H.264 encoding of it, compared with installed Chrome headless; includes decoder color-conversion and resampling differences",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

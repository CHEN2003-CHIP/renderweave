#!/usr/bin/env python3
"""Verify local TTF/WOFF/WOFF2 and data-URL fonts reach the DOM text pipeline."""

from __future__ import annotations

import argparse
import base64
import hashlib
import json
import math
import subprocess
import time
from pathlib import Path

import numpy as np
from fontTools.ttLib import TTFont
from PIL import Image


def rgba_hash(path: Path) -> str:
    return hashlib.sha256(Image.open(path).convert("RGBA").tobytes()).hexdigest()


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--chrome", default="C:/Program Files/Google/Chrome/Application/chrome.exe"
    )
    parser.add_argument("--output-dir", default="target/evidence/webfonts")
    parser.add_argument("--result", default="docs/results/webfont.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    chrome = Path(arguments.chrome).resolve()
    output_dir = (root / arguments.output_dir).resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    for required in (cli, chrome, root / "assets/fonts/DejaVuSans.ttf"):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")
    source = root / "assets/fonts/DejaVuSans.ttf"
    (output_dir / "brand.ttf").write_bytes(source.read_bytes())
    font = TTFont(source)
    font.flavor = "woff"
    font.save(output_dir / "brand.woff")
    font = TTFont(source)
    font.flavor = "woff2"
    font.save(output_dir / "brand.woff2")
    formats = {
        "ttf": ("brand.ttf", "truetype", False),
        "woff": ("brand.woff", "woff", False),
        "woff2": ("brand.woff2", "woff2", False),
        "data-woff2": ("brand.woff2", "woff2", True),
    }
    style = "html,body{margin:0;width:100%;height:100%;background:#0f172a;color:#f8fafc;overflow:hidden}div{position:absolute;left:8px;top:4px;font:30px/48px Brand;white-space:nowrap}"
    cases = {}
    started = time.perf_counter()
    for name, (filename, format_name, inline) in formats.items():
        payload = output_dir / filename
        source_value = (
            f"data:font/{format_name};base64,{base64.b64encode(payload.read_bytes()).decode()}"
            if inline
            else filename
        )
        page = output_dir / f"{name}.html"
        page.write_text(
            f'<!doctype html><html><head><style>@font-face{{font-family:Brand;src:url("{source_value}") format("{format_name}")}}{style}</style></head><body><div>Weave 123</div></body></html>',
            encoding="utf-8",
        )
        rust = output_dir / f"rust-{name}.png"
        receipt = json.loads(
            subprocess.run(
                [str(cli), "render-web-preview", "--input", str(page), "--output", str(rust), "--width", "240", "--height", "60", "--time", "0"],
                check=True,
                capture_output=True,
                text=True,
                timeout=30,
            ).stdout
        )
        browser = output_dir / f"chrome-{name}.png"
        browser.unlink(missing_ok=True)
        subprocess.run(
            [
                str(chrome), "--headless=new", "--no-sandbox", "--disable-gpu", "--hide-scrollbars",
                "--force-device-scale-factor=1", "--window-size=240,60",
                "--run-all-compositor-stages-before-draw", "--virtual-time-budget=3000",
                "--no-first-run", "--disable-background-networking",
                f"--user-data-dir={output_dir / ('profile-' + name)}", f"--screenshot={browser}", page.as_uri(),
            ],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=30,
        )
        left = np.asarray(Image.open(rust).convert("RGB"), dtype=np.int16)
        right = np.asarray(Image.open(browser).convert("RGB"), dtype=np.int16)
        difference = np.abs(left - right)
        mse = float(np.mean(difference.astype(np.float64) ** 2))
        cases[name] = {
            "font_bytes": payload.stat().st_size,
            "receipt": receipt,
            "rust_rgba_sha256": rgba_hash(rust),
            "rust_painted_pixels": int(np.sum(np.max(left, axis=2) > 100)),
            "chrome_painted_pixels": int(np.sum(np.max(right, axis=2) > 100)),
            "rust_vs_chrome": {
                "psnr_db": 10.0 * math.log10(255.0**2 / mse),
                "mean_absolute_channel_difference": float(np.mean(difference)),
                "maximum_channel_difference": int(np.max(difference)),
                "channels_over_sixteen_levels": int(np.sum(difference > 16)),
            },
        }
    hashes = {case["rust_rgba_sha256"] for case in cases.values()}
    if len(hashes) != 1:
        raise RuntimeError(f"font formats produced different Rust pixels: {hashes}")
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "cases": cases,
        "all_rust_formats_identical": True,
        "rust_rgba_sha256": next(iter(hashes)),
        "wall_ms": (time.perf_counter() - started) * 1000,
        "font": "assets/fonts/DejaVuSans.ttf relabeled via CSS @font-face descriptors",
        "boundary": "DOM text loading through Blitz/Parley; Canvas @font-face and font-weight synthesis are separate, and Chrome Windows font masks differ from Rust grayscale glyphs",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

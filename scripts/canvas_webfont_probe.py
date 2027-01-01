#!/usr/bin/env python3
"""Verify Canvas 2D uses document-scoped CSS @font-face fonts in four formats."""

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
    parser.add_argument("--output-dir", default="target/evidence/canvas-webfonts")
    parser.add_argument("--result", default="docs/results/canvas-webfonts.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    chrome = Path(arguments.chrome).resolve()
    output_dir = (root / arguments.output_dir).resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    source = root / "assets/fonts/DejaVuSans.ttf"
    for required in (cli, chrome, source):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")
    (output_dir / "brand.ttf").write_bytes(source.read_bytes())
    font = TTFont(source)
    font.flavor = "woff"
    font.save(output_dir / "brand.woff")
    font = TTFont(source)
    font.flavor = "woff2"
    font.save(output_dir / "brand.woff2")
    data = base64.b64encode((output_dir / "brand.woff2").read_bytes()).decode()
    formats = {
        "ttf": ("brand.ttf", "truetype"),
        "woff": ("brand.woff", "woff"),
        "woff2": ("brand.woff2", "woff2"),
        "data-woff2": (f"data:font/woff2;base64,{data}", "woff2"),
        "fallback": (None, None),
    }
    base_css = "html,body{margin:0;width:100%;height:100%;background:#0f172a;overflow:hidden}canvas{display:block;width:240px;height:60px}"
    cases = {}
    for name, (font_source, format_name) in formats.items():
        rule = ""
        if font_source is not None:
            rule = f'@font-face{{font-family:CanvasBrand;src:url("{font_source}") format("{format_name}")}}'
            family = "CanvasBrand"
        else:
            family = "CanvasBrand"
        page = output_dir / f"{name}.html"
        page.write_text(
            f'''<!doctype html><html><head><style>{rule}{base_css}</style></head><body><canvas id="c" width="240" height="60"></canvas><script>const c=document.getElementById('c'),x=c.getContext('2d');function draw(){{x.fillStyle='#0f172a';x.fillRect(0,0,240,60);x.fillStyle='#f8fafc';x.font='30px {family}';x.textBaseline='top';x.fillText('Weave 123',8,8);}}if(document.fonts&&document.fonts.load)document.fonts.load('30px {family}').then(draw);else draw();</script></body></html>''',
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
        if name != "fallback":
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
            comparison = {
                "psnr_db": 10.0 * math.log10(255.0**2 / mse),
                "mean_absolute_channel_difference": float(np.mean(difference)),
                "maximum_channel_difference": int(np.max(difference)),
                "channels_over_sixteen_levels": int(np.sum(difference > 16)),
                "chrome_painted_pixels": int(np.sum(np.max(right, axis=2) > 100)),
            }
        else:
            comparison = None
        cases[name] = {
            "receipt": receipt,
            "rust_rgba_sha256": rgba_hash(rust),
            "rust_painted_pixels": int(np.sum(np.max(np.asarray(Image.open(rust).convert("RGB")), axis=2) > 100)),
            "rust_vs_chrome": comparison,
        }
    hashes = {cases[name]["rust_rgba_sha256"] for name in ("ttf", "woff", "woff2", "data-woff2")}
    if len(hashes) != 1 or cases["fallback"]["rust_rgba_sha256"] in hashes:
        raise RuntimeError(f"Canvas webfont format/fallback mismatch: {cases}")
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "cases": cases,
        "all_webfont_formats_identical": True,
        "registered_hash": next(iter(hashes)),
        "fallback_hash": cases["fallback"]["rust_rgba_sha256"],
        "boundary": "Per-document static CSS @font-face registration for Canvas 2D; dynamic JavaScript FontFace and Canvas font fallback lists remain open",
    }
    result = (root / arguments.result).resolve()
    result.parent.mkdir(parents=True, exist_ok=True)
    result.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Compare local/data-URL CSS background assets rendered by Blitz and Chrome."""

from __future__ import annotations

import argparse
import json
import math
import subprocess
import time
from pathlib import Path
from urllib.parse import quote

import numpy as np
from PIL import Image


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--chrome", default="C:/Program Files/Google/Chrome/Application/chrome.exe"
    )
    parser.add_argument("--output-dir", default="target/evidence/css-assets")
    parser.add_argument("--result", default="docs/results/css-local-assets.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    chrome = Path(arguments.chrome).resolve()
    output_dir = (root / arguments.output_dir).resolve()
    assets = output_dir / "assets"
    assets.mkdir(parents=True, exist_ok=True)
    for required in (cli, chrome):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")

    pattern = Image.new("RGBA", (16, 16), (0, 0, 0, 0))
    for y in range(16):
        for x in range(16):
            if x < 8 and y < 8:
                color = (249, 115, 22, 255)
            elif x >= 8 and y < 8:
                color = (56, 189, 248, 170)
            elif x < 8:
                color = (168, 85, 247, 255)
            else:
                color = (34, 197, 94, 255)
            pattern.putpixel((x, y), color)
    pattern.save(assets / "pattern.png")
    (assets / "badge.svg").write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48"><defs><linearGradient id="g"><stop stop-color="#38bdf8"/><stop offset="1" stop-color="#7c3aed"/></linearGradient></defs><rect x="4" y="4" width="40" height="40" rx="10" fill="url(#g)"/><circle cx="24" cy="24" r="9" fill="#facc15"/></svg>',
        encoding="utf-8",
    )
    inline = quote(
        "<svg xmlns='http://www.w3.org/2000/svg' width='48' height='48'><rect width='48' height='48' rx='8' fill='#ef4444'/><circle cx='24' cy='24' r='10' fill='#ffffff'/></svg>",
        safe="",
    )
    page = output_dir / "page2.html"
    prefix = """<!doctype html><html><head><style>
        html,body{margin:0;width:100%;height:100%;background:#08121c;overflow:hidden}
        .tile{position:absolute;left:0;top:0;width:64px;height:64px;background-image:url(assets/pattern.png);background-repeat:repeat;background-size:16px 16px}
        .badge{position:absolute;left:80px;top:12px;width:48px;height:48px;background-image:url(assets/badge.svg);background-repeat:no-repeat;background-size:48px 48px}
        .data{position:absolute;left:144px;top:12px;width:48px;height:48px;background-repeat:no-repeat;background-size:48px 48px}
        </style></head><body><div class="tile"></div><div class="badge"></div><div class="data" style="background-image:url('data:image/svg+xml,"""
    page.write_text(prefix + inline + "')\"></div></body></html>", encoding="utf-8")
    rust = output_dir / "rust2.png"
    started = time.perf_counter()
    receipt = json.loads(
        subprocess.run(
            [str(cli), "render-web-preview", "--input", str(page), "--output", str(rust), "--width", "208", "--height", "72", "--time", "0"],
            check=True,
            capture_output=True,
            text=True,
            timeout=30,
        ).stdout
    )
    wall_ms = (time.perf_counter() - started) * 1000
    browser = output_dir / "chrome2.png"
    browser.unlink(missing_ok=True)
    subprocess.run(
        [
            str(chrome), "--headless=new", "--no-sandbox", "--disable-gpu", "--hide-scrollbars",
            "--force-device-scale-factor=1", "--window-size=208,72",
            "--run-all-compositor-stages-before-draw", "--no-first-run",
            "--disable-background-networking", f"--user-data-dir={output_dir / 'profile2'}",
            f"--screenshot={browser}", page.as_uri(),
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
    samples = {
        "bitmap_tile_origin": left[2, 2].tolist(),
        "bitmap_tile_half_alpha": left[2, 10].tolist(),
        "local_svg_center": left[36, 104].tolist(),
        "data_svg_center": left[36, 168].tolist(),
    }
    if mse == 0 or samples["local_svg_center"] == [8, 18, 28] or samples["data_svg_center"] != [255, 255, 255]:
        raise RuntimeError(f"CSS asset rendering failed: {samples}")
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "width": 208,
        "height": 72,
        "rust_vs_chrome": {
            "channels": int(difference.size),
            "psnr_db": 10.0 * math.log10(255.0**2 / mse),
            "mean_absolute_channel_difference": float(np.mean(difference)),
            "maximum_channel_difference": int(np.max(difference)),
            "channels_over_sixteen_levels": int(np.sum(difference > 16)),
        },
        "samples": samples,
        "assets": ["16x16 RGBA PNG repeated 4x4", "local 48x48 gradient SVG", "percent-encoded data-URL SVG"],
        "receipt": receipt,
        "external_wall_ms": wall_ms,
        "boundary": "Static CSS background-image resources only on one host; network URLs remain rejected",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

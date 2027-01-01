#!/usr/bin/env python3
"""Compare srcset/picture candidate selection and currentSrc with Chrome."""

from __future__ import annotations

import argparse
import json
import math
import subprocess
import time
from pathlib import Path

import numpy as np
from PIL import Image


PAGE = """<!doctype html><html><head><style>
html,body{margin:0;width:100%;height:100%;background:#000;overflow:hidden}
img{position:absolute;top:8px;width:32px;height:32px;display:block}
#d{left:8px}#w{left:48px}#p{left:88px}#f{left:128px}#t{left:168px}
</style></head><body>
<img id="d" src="fallback.png" srcset="red.png 1x, green.png 2x">
<img id="w" sizes="50px" src="fallback.png" srcset="yellow.png 32w, purple.png 64w">
<picture><source media="(min-width: 100px)" type="image/png" srcset="cyan.png"><img id="p" src="fallback.png"></picture>
<picture><source media="(max-width: 80px)" srcset="green.png"><img id="f" src="blue.png"></picture>
<picture><source type="image/x-unknown" srcset="red.png"><source type="image/png" srcset="green.png"><img id="t" src="fallback.png"></picture>
<script>const expected={d:'red.png',w:'purple.png',p:'cyan.png',f:'blue.png',t:'green.png'};
for(const [id,suffix] of Object.entries(expected)){const value=document.getElementById(id).currentSrc;
if(!value.endsWith(suffix))throw new Error(id+' currentSrc '+value+' expected '+suffix);}</script>
</body></html>"""


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--chrome", default="C:/Program Files/Google/Chrome/Application/chrome.exe"
    )
    parser.add_argument("--output-dir", default="target/evidence/responsive-images")
    parser.add_argument("--result", default="docs/results/responsive-images.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    chrome = Path(arguments.chrome).resolve()
    output_dir = (root / arguments.output_dir).resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    for required in (cli, chrome):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")
    colors = {
        "fallback": (10, 10, 10), "red": (239, 68, 68), "green": (34, 197, 94),
        "yellow": (250, 204, 21), "purple": (168, 85, 247), "cyan": (56, 189, 248),
        "blue": (37, 99, 235),
    }
    for name, color in colors.items():
        Image.new("RGB", (32, 32), color).save(output_dir / f"{name}.png")
    page = output_dir / "page.html"
    page.write_text(PAGE, encoding="utf-8")
    rust = output_dir / "rust.png"
    started = time.perf_counter()
    receipt = json.loads(
        subprocess.run(
            [str(cli), "render-web-preview", "--input", str(page), "--output", str(rust), "--width", "208", "--height", "48", "--time", "0"],
            check=True,
            capture_output=True,
            text=True,
            timeout=30,
        ).stdout
    )
    wall_ms = (time.perf_counter() - started) * 1000
    browser = output_dir / "chrome.png"
    browser.unlink(missing_ok=True)
    subprocess.run(
        [
            str(chrome), "--headless=new", "--no-sandbox", "--disable-gpu", "--hide-scrollbars",
            "--force-device-scale-factor=1", "--window-size=208,48",
            "--run-all-compositor-stages-before-draw", "--no-first-run",
            "--disable-background-networking", f"--user-data-dir={output_dir / 'chrome-profile'}",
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
    positions = [12, 52, 92, 132, 172]
    rust_pixels = [left[20, x].tolist() for x in positions]
    chrome_pixels = [right[20, x].tolist() for x in positions]
    expected = [[239, 68, 68], [168, 85, 247], [56, 189, 248], [37, 99, 235], [34, 197, 94]]
    if rust_pixels != expected or chrome_pixels != expected or int(np.max(difference)) != 0:
        raise RuntimeError(f"responsive candidate pixels mismatch: {rust_pixels}, {chrome_pixels}")
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "viewport": [208, 48],
        "dpr": 1,
        "rust_pixels": rust_pixels,
        "chrome_pixels": chrome_pixels,
        "channels": int(difference.size),
        "mean_absolute_channel_difference": float(np.mean(difference)),
        "maximum_channel_difference": int(np.max(difference)),
        "psnr_db": None if mse == 0 else 10.0 * math.log10(255.0**2 / mse),
        "current_src_asserted": {"d": "red.png", "w": "purple.png", "p": "cyan.png", "f": "blue.png", "t": "green.png"},
        "receipt": receipt,
        "external_wall_ms": wall_ms,
        "boundary": "Static DPR=1 selection for density/width descriptors and simple picture media/type; arbitrary sizes/media queries and dynamic srcset are not claimed",
    }
    result = (root / arguments.result).resolve()
    result.parent.mkdir(parents=True, exist_ok=True)
    result.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

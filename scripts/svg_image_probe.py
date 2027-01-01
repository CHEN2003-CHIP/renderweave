#!/usr/bin/env python3
"""Compare Rust resvg and Chrome rendering for local/data-URL SVG images."""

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
from PIL import Image


SHAPES = """<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop stop-color="#38bdf8"/><stop offset="1" stop-color="#7c3aed"/></linearGradient></defs>
<rect x="5" y="5" width="86" height="86" rx="18" fill="url(#g)"/>
<circle cx="66" cy="30" r="18" fill="#facc15" fill-opacity="0.8"/>
<path d="M20 66 C34 44 48 82 76 56" fill="none" stroke="#fff" stroke-width="6" stroke-linecap="round"/>
<g transform="translate(68 64) rotate(18)"><rect x="-3" y="-12" width="6" height="24" rx="3" fill="#f97316"/></g>"""
TEXT = '<text x="16" y="26" font-family="Arial" font-size="18" font-weight="700" fill="#0f172a">RW</text>'


def svg(body: str) -> str:
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96" viewBox="0 0 96 96">{body}</svg>'


def compare(rust: Path, chrome: Path) -> dict[str, float | int]:
    left = np.asarray(Image.open(rust).convert("RGB"), dtype=np.int16)
    right = np.asarray(Image.open(chrome).convert("RGB"), dtype=np.int16)
    difference = np.abs(left - right)
    mse = float(np.mean(difference.astype(np.float64) ** 2))
    return {
        "channels": int(difference.size),
        "psnr_db": 10.0 * math.log10(255.0**2 / mse) if mse else None,
        "mean_absolute_channel_difference": float(np.mean(difference)),
        "maximum_channel_difference": int(np.max(difference)),
        "channels_over_sixteen_levels": int(np.sum(difference > 16)),
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--chrome", default="C:/Program Files/Google/Chrome/Application/chrome.exe"
    )
    parser.add_argument("--output-dir", default="target/evidence/svg")
    parser.add_argument("--result", default="docs/results/svg-image.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    chrome = Path(arguments.chrome).resolve()
    output_dir = (root / arguments.output_dir).resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    for required in (cli, chrome):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")
    cases = {}
    for name, body in [("shapes", SHAPES), ("vector-text", SHAPES + TEXT)]:
        vector = output_dir / f"{name}.svg"
        vector.write_text(svg(body), encoding="utf-8")
        page = output_dir / f"{name}.html"
        page.write_text(
            '<!doctype html><html><head><style>html,body{margin:0;width:100%;height:100%;background:#0f172a;overflow:hidden}img{display:block;width:96px;height:96px}</style></head><body>'
            f'<img src="{name}.svg"></body></html>',
            encoding="utf-8",
        )
        rust = output_dir / f"rust-{name}.png"
        receipt = json.loads(
            subprocess.run(
                [str(cli), "render-web-preview", "--input", str(page), "--output", str(rust), "--width", "96", "--height", "96", "--time", "0"],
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
                str(chrome), "--headless=new", "--no-sandbox", "--disable-gpu",
                "--hide-scrollbars", "--force-device-scale-factor=1", "--window-size=96,96",
                "--run-all-compositor-stages-before-draw", "--no-first-run",
                "--disable-background-networking", f"--user-data-dir={output_dir / ('profile-' + name)}",
                f"--screenshot={browser}", page.as_uri(),
            ],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=30,
        )
        cases[name] = {"receipt": receipt, **compare(rust, browser)}

    inline = svg(SHAPES + TEXT)
    encoded = base64.b64encode(inline.encode()).decode()
    data_page = output_dir / "data-url.html"
    data_page.write_text(
        '<!doctype html><html><head><style>html,body{margin:0;width:100%;height:100%;background:#0f172a;overflow:hidden}img{display:block;width:96px;height:96px}</style></head><body>'
        f'<img src="data:image/svg+xml;base64,{encoded}"></body></html>',
        encoding="utf-8",
    )
    data_png = output_dir / "rust-data-url.png"
    started = time.perf_counter()
    data_receipt = json.loads(
        subprocess.run(
            [str(cli), "render-web-preview", "--input", str(data_page), "--output", str(data_png), "--width", "96", "--height", "96", "--time", "0"],
            check=True,
            capture_output=True,
            text=True,
            timeout=30,
        ).stdout
    )
    data_wall = (time.perf_counter() - started) * 1000
    local = np.asarray(Image.open(output_dir / "rust-vector-text.png").convert("RGB"))
    embedded = np.asarray(Image.open(data_png).convert("RGB"))
    if not np.array_equal(local, embedded):
        raise RuntimeError("SVG data URL pixels differ from the equivalent local file")
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "cases": cases,
        "data_url": {
            "receipt": data_receipt,
            "wall_ms": data_wall,
            "sha256": hashlib.sha256(Image.open(data_png).convert("RGBA").tobytes()).hexdigest(),
            "equal_to_local_svg": True,
        },
        "implementation": "resvg 0.50.0 / usvg 0.50.0, aligned with Blitz's SVG stack on tiny-skia 0.12.0",
        "boundary": "Two fixed 96x96 SVGs on one Windows host; text differences include Chrome platform font antialiasing, not arbitrary SVG animation, filters or cross-platform font identity",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

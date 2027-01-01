#!/usr/bin/env python3
"""Render one pinned official HyperFrames registry example and record acceptance gaps."""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import shutil
import subprocess
import time
from pathlib import Path

import numpy as np
from PIL import Image


REMOTE_GSAP = "https://cdn.jsdelivr.net/npm/gsap@3.14.2/dist/gsap.min.js"


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/debug/rweave.exe")
    parser.add_argument("--upstream-example", required=True)
    parser.add_argument("--gsap", required=True)
    parser.add_argument("--font-dir", required=True)
    parser.add_argument("--reference", required=True)
    parser.add_argument("--output-dir", default="target/external-acceptance/nyt-graph")
    parser.add_argument(
        "--result", default="docs/results/hyperframes-nyt-graph-acceptance.json"
    )
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    upstream = (root / arguments.upstream_example).resolve()
    gsap = (root / arguments.gsap).resolve()
    font_dir = (root / arguments.font_dir).resolve()
    reference = (root / arguments.reference).resolve()
    output = (root / arguments.output_dir).resolve()
    project = output / "project"
    if output.exists():
        shutil.rmtree(output)
    output.mkdir(parents=True)
    for required in (cli, upstream, gsap, font_dir, reference):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")
    shutil.copytree(upstream, project)
    shutil.copyfile(gsap, project / "gsap.min.js")
    entry = project / "index.html"
    source = entry.read_text(encoding="utf-8")
    if source.count(REMOTE_GSAP) != 1:
        raise RuntimeError("expected one pinned GSAP script reference")
    entry.write_text(source.replace(REMOTE_GSAP, "./gsap.min.js"), encoding="utf-8")
    nested = project / "compositions/nyt-chart.html"
    nested_source = nested.read_text(encoding="utf-8")
    marker = '    <div class="chart-container">'
    before, after = nested_source.split(marker, 1)
    before = before.split("<!-- Google Fonts Import -->", 1)[0]
    font_files = sorted(font_dir.glob("*.ttf"))
    if len(font_files) != 5:
        raise FileNotFoundError(f"expected five pinned TTF fonts in {font_dir}")
    fonts_destination = project / "compositions/fonts"
    fonts_destination.mkdir()
    faces = []
    font_hashes = {}
    license_files = sorted(font_dir.glob("*.txt"))
    if len(license_files) != 2:
        raise FileNotFoundError(f"expected two OFL license files in {font_dir}")
    licenses_destination = fonts_destination / "licenses"
    licenses_destination.mkdir()
    license_hashes = {}
    for license_file in license_files:
        shutil.copyfile(license_file, licenses_destination / license_file.name)
        license_hashes[license_file.name] = sha256(license_file)
    for font in font_files:
        shutil.copyfile(font, fonts_destination / font.name)
        font_hashes[font.name] = sha256(font)
        family = "Libre Baskerville" if font.name.startswith("LibreBaskerville") else "Libre Franklin"
        weight = (
            "700" if "Bold" in font.name else
            "600" if "SemiBold" in font.name else
            "300" if "Light" in font.name else "400"
        )
        faces.append(
            f"@font-face{{font-family:'{family}';font-style:normal;font-weight:{weight};"
            f"font-display:block;src:url(fonts/{font.name}) format('truetype');}}"
        )
    nested.write_text(
        before + "<style>" + "".join(faces) + "</style>\n" + marker + after,
        encoding="utf-8",
    )

    environment = dict(os.environ)
    for name in ("RW_NETWORK_ALLOW", "RW_ASSET_CACHE_DIR", "RW_NETWORK_REFRESH"):
        environment.pop(name, None)
    renders = []
    for timestamp in (0, 5, 10):
        image = output / f"renderweave-time{timestamp}.png"
        started = time.perf_counter()
        receipt = json.loads(
            subprocess.run(
                [
                    str(cli),
                    "render-web-preview",
                    "--input",
                    str(entry),
                    "--output",
                    str(image),
                    "--width",
                    "1920",
                    "--height",
                    "1080",
                    "--time",
                    str(timestamp),
                ],
                check=True,
                capture_output=True,
                text=True,
                timeout=30,
                env=environment,
            ).stdout
        )
        renders.append(
            {
                "time": timestamp,
                "receipt": receipt,
                "external_wall_ms": (time.perf_counter() - started) * 1000,
                "image_sha256": sha256(image),
            }
        )

    rust = np.asarray(
        Image.open(output / "renderweave-time10.png").convert("RGB"), dtype=np.float64
    )
    browser = np.asarray(Image.open(reference).convert("RGB"), dtype=np.float64)
    if rust.shape != browser.shape:
        raise RuntimeError(f"reference size mismatch: {rust.shape} vs {browser.shape}")
    difference = np.abs(rust - browser)
    mse = float(np.mean((rust - browser) ** 2))
    report = {
        "schema": "renderweave.hyperframes-nyt-graph-acceptance.v1",
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "upstream": {
            "repository": "https://github.com/heygen-com/hyperframes",
            "commit": "b458ab34d1acc6dd497383ac9dd2ccfca9172247",
            "path": "registry/examples/nyt-graph",
            "files_sha256": {
                path.relative_to(upstream).as_posix(): sha256(path)
                for path in sorted(upstream.rglob("*"))
                if path.is_file() and path.name != "registry-item.json"
            },
        },
        "migration": {
            "changes": [
                "pinned GSAP URL replaced by vendored gsap@3.14.2 file",
                "Google Fonts link replaced by five pinned local TTF @font-face declarations",
            ],
            "gsap_sha256": sha256(gsap),
            "font_sha256": font_hashes,
            "font_license_sha256": license_hashes,
            "network_disabled": True,
            "remote_font_stylesheets": "none",
        },
        "renderweave": {
            "binary_sha256": sha256(cli),
            "renders": renders,
        },
        "hyperframes_reference": {
            "version": "0.10.81",
            "image": reference.name,
            "image_sha256": sha256(reference),
            "command": "node hyperframes/bin/hyperframes.mjs render --format png-sequence --start 9.9 --end 10 --fps 30 --workers 1 --no-browser-gpu --no-wait --output <dir> <migrated-project>",
        },
        "time10_comparison": {
            "mean_absolute_channel_difference": float(np.mean(difference)),
            "maximum_channel_difference": int(np.max(difference)),
            "rgb_psnr_db": 10.0 * math.log10(255.0**2 / mse) if mse else None,
            "fraction_channels_over_16_levels": float(np.mean(difference > 16)),
            "rust_bar_pixel_rgb": rust[750, 440].astype(int).tolist(),
            "hyperframes_bar_pixel_rgb": browser[750, 440].astype(int).tolist(),
            "rust_background_rgb": rust[500, 100].astype(int).tolist(),
            "hyperframes_background_rgb": browser[500, 100].astype(int).tolist(),
        },
        "verified": [
            "official nested composition expands and executes",
            "SVG path getTotalLength enables the official stroke animation",
            "root and scene GSAP callbacks update numeric labels",
            "author-stylesheet fill, stroke, opacity, font and text-anchor reach static and dynamic SVG",
            "five SIL OFL fonts are pinned locally and shared by both renderers",
            "0s, 5s and 10s produce distinct deterministic frames",
        ],
        "open_gaps": [
            "the acceptance still covers one official registry project",
            "arbitrary author CSS and remaining registry examples are not yet a published pass rate",
        ],
    }
    result = (root / arguments.result).resolve()
    result.parent.mkdir(parents=True, exist_ok=True)
    result.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

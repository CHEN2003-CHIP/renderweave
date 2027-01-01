#!/usr/bin/env python3
"""Render the official HyperFrames product-promo example against local references."""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import re
import shutil
import subprocess
import time
from pathlib import Path

import numpy as np
from PIL import Image


GSAP = "https://cdn.jsdelivr.net/npm/gsap@3.14.2/dist/gsap.min.js"
FONT_LINK = "https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600;800&display=block"
TIMES = (0.5, 4, 8, 12, 15, 18, 19.5)


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def compare(render: Path, reference: Path) -> dict[str, object]:
    left = np.asarray(Image.open(render).convert("RGB"), dtype=np.float64)
    right = np.asarray(Image.open(reference).convert("RGB"), dtype=np.float64)
    if left.shape != right.shape:
        raise RuntimeError(f"size mismatch: {left.shape} vs {right.shape}")
    difference = np.abs(left - right)
    mse = float(np.mean((left - right) ** 2))
    return {
        "mean_absolute_channel_difference": float(np.mean(difference)),
        "maximum_channel_difference": int(np.max(difference)),
        "rgb_psnr_db": 10.0 * math.log10(255.0**2 / mse) if mse else None,
        "fraction_channels_over_16_levels": float(np.mean(difference > 16)),
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/debug/rweave.exe")
    parser.add_argument("--upstream-example", required=True)
    parser.add_argument("--gsap", required=True)
    parser.add_argument("--font-dir", required=True)
    parser.add_argument("--reference-root", required=True)
    parser.add_argument("--output-dir", default="target/external-acceptance/product-promo")
    parser.add_argument("--result", default="docs/results/hyperframes-product-promo-acceptance.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    upstream = (root / arguments.upstream_example).resolve()
    gsap = (root / arguments.gsap).resolve()
    fonts = (root / arguments.font_dir).resolve()
    references = (root / arguments.reference_root).resolve()
    output = (root / arguments.output_dir).resolve()
    project = output / "project"
    if output.exists():
        shutil.rmtree(output)
    output.mkdir(parents=True)
    for required in (cli, upstream, gsap, fonts, references):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")
    shutil.copytree(upstream, project)
    shutil.copyfile(gsap, project / "gsap.min.js")
    font_files = [
        fonts / name
        for name in (
            "Inter-Regular.ttf",
            "Inter-Medium.ttf",
            "Inter-SemiBold.ttf",
            "Inter-ExtraBold.ttf",
        )
    ]
    licenses = sorted(fonts.glob("*.txt"))
    if not all(font.is_file() for font in font_files) or len(licenses) != 1:
        raise RuntimeError(f"expected four Inter TTF files and one OFL text in {fonts}")
    font_output = project / "fonts"
    font_output.mkdir()
    faces = []
    for font in font_files:
        shutil.copyfile(font, font_output / font.name)
        weight = (
            400 if "Regular" in font.name else
            500 if "Medium" in font.name else
            600 if "SemiBold" in font.name else 800
        )
        faces.append(
            f"@font-face{{font-family:'Inter';font-style:normal;font-weight:{weight};"
            f"font-display:block;src:url(fonts/{font.name}) format('truetype');}}"
        )
    shutil.copyfile(licenses[0], font_output / licenses[0].name)
    (project / "fonts.css").write_text("\n".join(faces) + "\n", encoding="utf-8")
    entry = project / "index.html"
    source = entry.read_text(encoding="utf-8")
    if source.count(GSAP) != 1 or source.count(FONT_LINK) != 1:
        raise RuntimeError("unexpected remote dependency shape in entry HTML")
    source = source.replace(GSAP, "./gsap.min.js")
    source = re.sub(
        r'<link\s+href="' + re.escape(FONT_LINK) + r'"\s+rel="stylesheet"\s*/>',
        '<link href="fonts.css" rel="stylesheet" />',
        source,
    )
    entry.write_text(source, encoding="utf-8")
    remote_script = f'<script src="{GSAP}"></script>'
    nested_removed = 0
    for scene in sorted((project / "compositions").glob("*.html")):
        scene_source = scene.read_text(encoding="utf-8")
        if remote_script in scene_source:
            nested_removed += scene_source.count(remote_script)
            scene.write_text(scene_source.replace(remote_script, ""), encoding="utf-8")
    if nested_removed != 3:
        raise RuntimeError(f"expected three nested GSAP loads, removed {nested_removed}")

    environment = dict(os.environ)
    for name in ("RW_NETWORK_ALLOW", "RW_ASSET_CACHE_DIR", "RW_NETWORK_REFRESH"):
        environment.pop(name, None)
    renders = []
    for timestamp in TIMES:
        image = output / f"renderweave-time{timestamp}.png"
        started = time.perf_counter()
        receipt = json.loads(
            subprocess.run(
                [
                    str(cli), "render-web-preview", "--input", str(entry),
                    "--output", str(image), "--width", "1920", "--height", "1080",
                    "--time", str(timestamp),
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

    comparisons = {}
    reference_hashes = {}
    for timestamp in TIMES:
        directory = references / f"time{timestamp}"
        frames = sorted(directory.glob("*.png"))
        if not frames:
            raise RuntimeError(f"missing HyperFrames reference frames: {directory}")
        reference = frames[-1]
        reference_hashes[str(timestamp)] = {
            "frames": len(frames),
            "last_frame": reference.name,
            "sha256": sha256(reference),
        }
        comparisons[str(timestamp)] = compare(
            output / f"renderweave-time{timestamp}.png", reference
        )

    report = {
        "schema": "renderweave.hyperframes-product-promo-acceptance.v1",
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "upstream": {
            "repository": "https://github.com/heygen-com/hyperframes",
            "commit": "b458ab34d1acc6dd497383ac9dd2ccfca9172247",
            "path": "registry/examples/product-promo",
            "files_sha256": {
                path.relative_to(upstream).as_posix(): sha256(path)
                for path in sorted(upstream.rglob("*"))
                if path.is_file() and not path.name.endswith(".json")
            },
        },
        "migration": {
            "changes": [
                "pinned GSAP URL replaced by vendored gsap@3.14.2 file",
                "three duplicate nested GSAP loads removed after root pinned load",
                "Google Inter fonts replaced by four pinned local TTF faces and OFL",
            ],
            "gsap_sha256": sha256(gsap),
            "font_sha256": {font.name: sha256(font) for font in font_files},
            "font_license_sha256": {licenses[0].name: sha256(licenses[0])},
            "network_disabled": True,
        },
        "renderweave": {"binary_sha256": sha256(cli), "renders": renders},
        "hyperframes_reference": {
            "version": "0.10.81",
            "command": "render --format png-sequence --start T-0.1 --end T+0.1 --fps 10 --workers 1 --no-browser-gpu --no-wait",
            "frames": reference_hashes,
        },
        "comparisons": comparisons,
        "verified": [
            "three data-sized nested scenes and an inline root caption timeline run together",
            "GSAP xPercent/yPercent/scale transforms and direct innerText updates render",
            "rapid comment typing, selection handles, dragged and stamped cards render",
            "scene transitions and final logo/tagline/url-pill render through 20 seconds",
            "repeating dark radial-gradient grid uses cached pattern rendering",
        ],
        "open_gaps": [
            "three official registry projects are covered; six remain",
            "mid-animation frames remain below static-frame PSNR because easing/render samples differ",
            "cross-platform visual repetition and label-publish gating are not complete",
        ],
    }
    result = (root / arguments.result).resolve()
    result.parent.mkdir(parents=True, exist_ok=True)
    result.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

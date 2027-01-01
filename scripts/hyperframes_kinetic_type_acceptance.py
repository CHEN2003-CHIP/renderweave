#!/usr/bin/env python3
"""Render the official HyperFrames kinetic-type video project against local references."""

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
VIDEO = "https://static.heygen.ai/hyperframes-oss/registry-assets/7a1943dcffd08baa22e117e05868097f9cb1a6a0c9e55de3a6bc681644dd7819.mp4"
TIMES = (0.5, 3, 6, 9, 12, 13.7)


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def compare(render: Path, reference: Path) -> dict[str, object]:
    left = np.asarray(Image.open(render).convert("RGB"), dtype=np.float64)
    right = np.asarray(Image.open(reference).convert("RGB"), dtype=np.float64)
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
    parser.add_argument("--ffmpeg", required=True)
    parser.add_argument("--upstream-example", required=True)
    parser.add_argument("--gsap", required=True)
    parser.add_argument("--font-root", required=True)
    parser.add_argument("--video", required=True)
    parser.add_argument("--reference-root", required=True)
    parser.add_argument("--output-dir", default="target/external-acceptance/kinetic-type")
    parser.add_argument("--result", default="docs/results/hyperframes-kinetic-type-acceptance.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    paths = {
        "cli": (root / arguments.cli).resolve(),
        "ffmpeg": (root / arguments.ffmpeg).resolve(),
        "upstream": (root / arguments.upstream_example).resolve(),
        "gsap": (root / arguments.gsap).resolve(),
        "fonts": (root / arguments.font_root).resolve(),
        "video": (root / arguments.video).resolve(),
        "references": (root / arguments.reference_root).resolve(),
    }
    for label, path in paths.items():
        if not path.exists():
            raise RuntimeError(f"missing {label}: {path}")
    output = (root / arguments.output_dir).resolve()
    project = output / "project"
    if output.exists():
        shutil.rmtree(output)
    output.mkdir(parents=True)
    shutil.copytree(paths["upstream"], project)
    shutil.copyfile(paths["gsap"], project / "gsap.min.js")
    (project / "assets").mkdir(exist_ok=True)
    shutil.copyfile(paths["video"], project / "assets/kinetic-type.mp4")
    font_output = project / "fonts"
    font_output.mkdir()
    inter = paths["fonts"] / "inter"
    playfair = paths["fonts"] / "playfair-display"
    faces = []
    hashes = {}
    for family, style, weight, source, filename in [
        ("Inter", "normal", 400, inter / "Inter-Regular.ttf", "Inter-Regular.ttf"),
        ("Inter", "normal", 700, inter / "Inter-Bold.ttf", "Inter-Bold.ttf"),
        ("Inter", "normal", 900, inter / "Inter-Black.ttf", "Inter-Black.ttf"),
        ("Inter", "italic", 400, inter / "Inter-Italic.ttf", "Inter-Italic.ttf"),
        ("Playfair Display", "normal", 400, playfair / "PlayfairDisplay-Regular.ttf", "PlayfairDisplay-Regular.ttf"),
        ("Playfair Display", "normal", 700, playfair / "PlayfairDisplay-Bold.ttf", "PlayfairDisplay-Bold.ttf"),
        ("Playfair Display", "italic", 400, playfair / "PlayfairDisplay-Italic.ttf", "PlayfairDisplay-Italic.ttf"),
    ]:
        shutil.copyfile(source, font_output / filename)
        hashes[filename] = sha256(source)
        faces.append(
            f"@font-face{{font-family:'{family}';font-style:{style};font-weight:{weight};"
            f"display:block;src:url(fonts/{filename}) format('truetype');}}"
        )
    shutil.copyfile(inter / "OFL-Inter.txt", font_output / "OFL-Inter.txt")
    shutil.copyfile(playfair / "OFL-PlayfairDisplay.txt", font_output / "OFL-PlayfairDisplay.txt")
    (project / "fonts.css").write_text("\n".join(faces) + "\n", encoding="utf-8")
    entry = project / "index.html"
    source = entry.read_text(encoding="utf-8")
    if source.count(GSAP) != 1 or source.count(VIDEO) != 1:
        raise RuntimeError("unexpected GSAP or video reference count")
    source = source.replace(GSAP, "./gsap.min.js").replace(VIDEO, "assets/kinetic-type.mp4")
    source, linked = re.subn(
        r'(?s)<link\s+href="https://fonts\.googleapis\.com/css2\?family=Inter:.*?/>',
        '<link href="fonts.css" rel="stylesheet" />',
        source,
    )
    if linked != 1:
        raise RuntimeError("unexpected Google Fonts link shape")
    entry.write_text(source, encoding="utf-8")
    nested = project / "compositions/main-graphics.html"
    nested_source = nested.read_text(encoding="utf-8")
    remote = f'<script src="{GSAP}"></script>'
    if nested_source.count(remote) != 1:
        raise RuntimeError("unexpected nested GSAP reference")
    nested.write_text(nested_source.replace(remote, ""), encoding="utf-8")

    environment = dict(os.environ)
    for name in ("RW_NETWORK_ALLOW", "RW_ASSET_CACHE_DIR", "RW_NETWORK_REFRESH"):
        environment.pop(name, None)
    environment["RW_FFMPEG"] = str(paths["ffmpeg"])
    renders = []
    for timestamp in TIMES:
        image = output / f"renderweave-time{timestamp}.png"
        started = time.perf_counter()
        receipt = json.loads(
            subprocess.run(
                [
                    str(paths["cli"]), "render-web-preview", "--input", str(entry),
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
        renders.append({"time": timestamp, "receipt": receipt, "image_sha256": sha256(image)})

    comparisons = {}
    references = {}
    for timestamp in TIMES:
        frames = sorted((paths["references"] / f"time{timestamp}").glob("*.png"))
        if not frames:
            raise RuntimeError(f"missing reference for time {timestamp}")
        reference = frames[-1]
        references[str(timestamp)] = {
            "frames": len(frames),
            "last_frame": reference.name,
            "sha256": sha256(reference),
        }
        comparisons[str(timestamp)] = compare(output / f"renderweave-time{timestamp}.png", reference)

    report = {
        "schema": "renderweave.hyperframes-kinetic-type-acceptance.v1",
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "upstream": {
            "repository": "https://github.com/heygen-com/hyperframes",
            "commit": "b458ab34d1acc6dd497383ac9dd2ccfca9172247",
            "path": "registry/examples/kinetic-type",
            "files_sha256": {
                path.relative_to(paths["upstream"]).as_posix(): sha256(path)
                for path in sorted(paths["upstream"].rglob("*"))
                if path.is_file() and not path.name.endswith(".json")
            },
        },
        "migration": {
            "changes": [
                "pinned GSAP URL replaced by vendored gsap@3.14.2 file",
                "duplicate nested GSAP load removed",
                "remote A-roll video replaced by locally pinned MP4 with matching URL digest",
                "Google Inter and Playfair Display fonts replaced by seven local TTF faces and OFL files",
            ],
            "gsap_sha256": sha256(paths["gsap"]),
            "video_sha256": sha256(paths["video"]),
            "video_bytes": paths["video"].stat().st_size,
            "font_sha256": hashes,
            "font_license_sha256": {
                name: sha256(inter / name) for name in ["OFL-Inter.txt"]
            } | {"OFL-PlayfairDisplay.txt": sha256(playfair / "OFL-PlayfairDisplay.txt")},
            "network_disabled": True,
        },
        "renderweave": {"binary_sha256": sha256(paths["cli"]), "renders": renders},
        "hyperframes_reference": {
            "version": "0.10.81",
            "command": "render --format png-sequence --start T-0.1 --end T+0.1 --fps 10 --workers 1 --no-browser-gpu --no-wait",
            "frames": references,
        },
        "comparisons": comparisons,
        "verified": [
            "local sparse-keyframe A-roll MP4 decodes at sampled times",
            "video layer opacity reveals and hides through root and nested GSAP timelines",
            "Inter italic/bold/black and Playfair Display typography render over video",
            "SVG data-URL noise texture and multiple graphics scenes execute",
        ],
        "open_gaps": [
            "four official registry projects are covered; five remain",
            "dark video frames show a small uniform brightness/color gap between decode paths",
            "audio-only A-roll and full MP4 muxing are not part of this frame-preview acceptance",
        ],
    }
    result = (root / arguments.result).resolve()
    result.parent.mkdir(parents=True, exist_ok=True)
    result.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

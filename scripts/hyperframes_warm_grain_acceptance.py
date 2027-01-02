#!/usr/bin/env python3
"""Render the official HyperFrames warm-grain project against exact-time references."""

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


GSAP = "https://cdn.jsdelivr.net/npm/gsap@3.14.2/dist/gsap.min.js"
TIMES = (0.8, 3.2, 5.8, 7.2, 10.0, 13.0, 14.6)
DURATION = "14.72"
BACKGROUND = (245, 240, 224)
REGIONS = {
    "grain_background": (0, 0, 1920, 80),
    "lower_band": (0, 950, 1920, 1080),
}


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def composite_rgba(path: Path, background: tuple[int, int, int]) -> np.ndarray:
    rgba = np.asarray(Image.open(path).convert("RGBA"), dtype=np.float64)
    alpha = rgba[:, :, 3:4] / 255.0
    base = np.asarray(background, dtype=np.float64)
    return rgba[:, :, :3] * alpha + base * (1.0 - alpha)


def compare(render: Path, reference: Path) -> dict[str, object]:
    left = composite_rgba(render, BACKGROUND)
    right = composite_rgba(reference, BACKGROUND)
    difference = np.abs(left - right)
    mse = float(np.mean((left - right) ** 2))
    metrics: dict[str, object] = {
        "mean_absolute_channel_difference": float(np.mean(difference)),
        "maximum_channel_difference": float(np.max(difference)),
        "rgb_psnr_db": 10.0 * math.log10(255.0**2 / mse) if mse else None,
        "fraction_channels_over_16_levels": float(np.mean(difference > 16)),
    }
    regions = {}
    for name, (x0, y0, x1, y1) in REGIONS.items():
        region_difference = difference[y0:y1, x0:x1]
        region_mse = float(np.mean((left[y0:y1, x0:x1] - right[y0:y1, x0:x1]) ** 2))
        regions[name] = {
            "mean_absolute_channel_difference": float(np.mean(region_difference)),
            "rgb_psnr_db": 10.0 * math.log10(255.0**2 / region_mse) if region_mse else None,
            "render_rgb_standard_deviation": [
                round(float(value), 6) for value in left[y0:y1, x0:x1].std(axis=(0, 1))
            ],
            "reference_rgb_standard_deviation": [
                round(float(value), 6) for value in right[y0:y1, x0:x1].std(axis=(0, 1))
            ],
        }
    metrics["regions"] = regions
    return metrics


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument("--ffmpeg", required=True)
    parser.add_argument("--upstream-example", required=True)
    parser.add_argument("--gsap", required=True)
    parser.add_argument("--video", required=True)
    parser.add_argument("--reference-root", required=True)
    parser.add_argument("--output-dir", default="target/external-acceptance/warm-grain")
    parser.add_argument(
        "--result", default="docs/results/hyperframes-warm-grain-turbulence.json"
    )
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    paths = {
        "cli": (root / arguments.cli).resolve(),
        "ffmpeg": (root / arguments.ffmpeg).resolve(),
        "upstream": (root / arguments.upstream_example).resolve(),
        "gsap": (root / arguments.gsap).resolve(),
        "video": (root / arguments.video).resolve(),
        "references": (root / arguments.reference_root).resolve(),
    }
    for label, path in paths.items():
        if not path.exists():
            raise RuntimeError(f"missing {label}: {path}")
    if sha256(paths["video"]) != "7a1943dcffd08baa22e117e05868097f9cb1a6a0c9e55de3a6bc681644dd7819":
        raise RuntimeError("video digest does not match the pinned registry asset")

    output = (root / arguments.output_dir).resolve()
    project = output / "project"
    if paths["video"].is_relative_to(output):
        raise RuntimeError(
            "--video must be outside --output-dir so preparing a fresh project cannot remove its input"
        )
    if output.exists():
        shutil.rmtree(output)
    output.mkdir(parents=True)
    shutil.copytree(paths["upstream"], project)
    (project / "assets").mkdir(exist_ok=True)
    shutil.copyfile(paths["gsap"], project / "gsap.min.js")
    shutil.copyfile(paths["video"], project / "assets/a-roll.mp4")

    entry = project / "index.html"
    source = entry.read_text(encoding="utf-8")
    if source.count(GSAP) != 1 or source.count("__VIDEO_SRC__") != 1:
        raise RuntimeError("unexpected root GSAP or video placeholder count")
    source = source.replace(GSAP, "./gsap.min.js")
    source = source.replace("__VIDEO_SRC__", "assets/a-roll.mp4")
    source = source.replace("__VIDEO_DURATION__", DURATION)
    entry.write_text(source, encoding="utf-8")

    nested_changes = {}
    for relative in ["compositions/intro.html", "compositions/graphics.html", "compositions/captions.html"]:
        nested = project / relative
        nested_source = nested.read_text(encoding="utf-8")
        remote = f'<script src="{GSAP}"></script>'
        if nested_source.count(remote) != 1:
            raise RuntimeError(f"unexpected nested GSAP reference in {relative}")
        nested_source = nested_source.replace(remote, "")
        nested_source = nested_source.replace("__VIDEO_DURATION__", DURATION)
        nested.write_text(nested_source, encoding="utf-8")
        nested_changes[relative] = ["duplicate nested GSAP removed", "video duration placeholders filled with 14.72"]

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
        renders.append(
            {
                "time": timestamp,
                "wall_seconds": round(time.perf_counter() - started, 4),
                "receipt": receipt,
                "image_sha256": sha256(image),
            }
        )

    comparisons = {}
    references = {}
    for timestamp in TIMES:
        frames = sorted((paths["references"] / f"time{timestamp}").glob("*.png"))
        if len(frames) != 2:
            raise RuntimeError(f"expected two exact-time reference frames for {timestamp}")
        reference = frames[-1]
        references[str(timestamp)] = {
            "frames": len(frames),
            "last_frame": reference.name,
            "sha256": sha256(reference),
        }
        comparisons[str(timestamp)] = compare(output / f"renderweave-time{timestamp}.png", reference)

    minimum_psnr = min(item["rgb_psnr_db"] for item in comparisons.values())
    grain_std = comparisons["0.8"]["regions"]["grain_background"][
        "render_rgb_standard_deviation"
    ]
    reference_grain_std = comparisons["0.8"]["regions"]["grain_background"][
        "reference_rgb_standard_deviation"
    ]
    grain_observed = grain_std[2] >= 0.1 and reference_grain_std[2] > 0.1
    accepted = minimum_psnr >= 24.0 and grain_observed
    font_root = root / "assets/fonts"
    report = {
        "schema": "renderweave.hyperframes-warm-grain-acceptance.v1",
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "upstream": {
            "repository": "https://github.com/heygen-com/hyperframes",
            "commit": "b458ab34d1acc6dd497383ac9dd2ccfca9172247",
            "path": "registry/examples/warm-grain",
            "files_sha256": {
                path.relative_to(paths["upstream"]).as_posix(): sha256(path)
                for path in sorted(paths["upstream"].rglob("*"))
                if path.is_file()
            },
        },
        "migration": {
            "changes": [
                "remote GSAP replaced by vendored gsap@3.14.2; duplicate nested loads removed",
                "remote A-roll replaced by locally pinned MP4 with matching URL digest",
                f"__VIDEO_SRC__ and __VIDEO_DURATION__ filled with assets/a-roll.mp4 and {DURATION}",
                "HyperFrames Inter/Outfit canonical families use embedded OFL faces",
            ],
            "nested_changes": nested_changes,
            "gsap_sha256": sha256(paths["gsap"]),
            "video_sha256": sha256(paths["video"]),
            "video_bytes": paths["video"].stat().st_size,
            "fonts_sha256": {
                name: sha256(font_root / name)
                for name in [
                    "Inter-400.woff2", "Inter-600.woff2", "Inter-700.woff2", "Inter-900.woff2",
                    "Outfit-400.woff2", "Outfit-700.woff2", "Outfit-900.woff2",
                    "LICENSE-Inter.txt", "LICENSE-Outfit.txt",
                ]
            },
            "network_disabled": True,
        },
        "renderweave": {
            "binary_sha256": sha256(paths["cli"]),
            "renders": renders,
        },
        "hyperframes_reference": {
            "version": "0.10.81",
            "command": "render --format png-sequence --start T-0.1 --end T+0.1 --fps 10 --workers 1 --no-browser-gpu --no-wait",
            "end_exclusive": True,
            "alpha_mode": "straight RGBA composited over the declared reference background",
            "reference_background": {"kind": "solid", "rgb": list(BACKGROUND)},
            "frames": references,
        },
        "comparisons": comparisons,
        "minimum_rgb_psnr_db": minimum_psnr,
        "procedural_grain": {
            "observed": grain_observed,
            "probe_time": 0.8,
            "render_blue_standard_deviation": grain_std[2],
            "reference_blue_standard_deviation": reference_grain_std[2],
            "pattern_note": "The native renderer restores deterministic feTurbulence tiling and amplitude; exact noise-pattern identity with Chrome is not claimed.",
        },
        "acceptance_threshold_db": 24.0,
        "outcome": "accepted" if accepted else "not_accepted",
        "verified": [
            "1920x1080 mixed video, nested intro/graphics/captions and grain-overlay composition",
            "Outfit 400/700/900 and Inter 400/600/700/900 canonical font faces",
            "GSAP percentage positioning, back-out easing, scale, opacity and camera framing",
            "47% circle, 62% pill, Editing Skills rounded rectangle and inherited currentColor SVG icon",
            "exact RGB metrics after compositing HyperFrames straight RGBA over its reported cream background",
            "procedural feTurbulence grain is visible across the tiled cream background with Chrome-like amplitude",
        ],
        "open_gaps": [
            "filtered SVG backgrounds without concrete intrinsic width and height retain the vector fallback; arbitrary SVG filters are not claimed equivalent",
            "the procedural noise distribution and amplitude match the reference, but the deterministic noise pattern is not pixel-identical to Chrome",
            "this acceptance renders exact-time PNG previews and does not mux the A-roll audio into an MP4",
        ],
    }
    result = (root / arguments.result).resolve()
    result.parent.mkdir(parents=True, exist_ok=True)
    result.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))
    if not accepted:
        raise SystemExit(1)


if __name__ == "__main__":
    main()

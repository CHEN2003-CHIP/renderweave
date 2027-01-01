#!/usr/bin/env python3
"""Verify CSS background bytes invalidate completed-video artifact caches."""

from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import time
from pathlib import Path

import numpy as np
from PIL import Image


PAGE = """<!doctype html><html><head><style>
html,body{margin:0;width:100%;height:100%;background:#08121c;overflow:hidden}
.tile{width:32px;height:32px;background-image:url(bg.png);background-repeat:repeat;background-size:8px 8px}
</style></head><body><div class="tile"></div></body></html>"""


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument("--output-dir", default="target/evidence/css-cache")
    parser.add_argument("--result", default="docs/results/css-cache-invalidation.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    ffmpeg = (root / arguments.ffmpeg).resolve()
    output_dir = (root / arguments.output_dir).resolve()
    cache = output_dir / "cache"
    output_dir.mkdir(parents=True, exist_ok=True)
    if cache.exists():
        shutil.rmtree(cache)
    for required in (cli, ffmpeg):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")
    page = output_dir / "page.html"
    page.write_text(PAGE, encoding="utf-8")
    Image.new("RGB", (8, 8), (239, 68, 68)).save(output_dir / "bg.png")

    def render(name: str) -> tuple[dict, list[int]]:
        output = output_dir / f"{name}.mp4"
        receipt = json.loads(
            subprocess.run(
                [
                    str(cli), "render-web", "--input", str(page), "--output", str(output),
                    "--width", "32", "--height", "32", "--fps", "10", "--frames", "2",
                    "--ffmpeg", str(ffmpeg), "--cache-dir", str(cache),
                ],
                check=True,
                capture_output=True,
                text=True,
                timeout=60,
            ).stdout
        )
        frames = np.frombuffer(
            subprocess.check_output(
                [str(ffmpeg), "-v", "error", "-i", str(output), "-f", "rawvideo", "-pix_fmt", "rgb24", "-"],
                timeout=30,
            ),
            dtype=np.uint8,
        ).reshape(-1, 32, 32, 3)
        return receipt, frames[0, 4, 4].tolist()

    cold, cold_pixel = render("cold")
    warm, warm_pixel = render("warm")
    Image.new("RGB", (8, 8), (37, 99, 235)).save(output_dir / "bg.png")
    changed, changed_pixel = render("changed")
    cold_red = cold_pixel[0] > 180 and cold_pixel[1] < 120
    warm_red = warm_pixel == cold_pixel
    changed_blue = changed_pixel[2] > 180 and changed_pixel[0] < 100
    if not (
        not cold["artifact_cache_hit"]
        and cold["cache_misses"] == 2
        and warm["artifact_cache_hit"]
        and cold_red
        and warm_red
        and not changed["artifact_cache_hit"]
        and changed["cache_misses"] == 2
        and changed_blue
    ):
        raise RuntimeError(
            f"CSS cache invalidation failed: cold={cold}, warm={warm}, changed={changed}, pixels={cold_pixel, warm_pixel, changed_pixel}"
        )
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "cold": {"receipt": cold, "center_rgb": cold_pixel},
        "warm_same_asset": {"receipt": warm, "center_rgb": warm_pixel},
        "changed_png_only": {"receipt": changed, "center_rgb": changed_pixel},
        "boundary": "One HTML page and local background PNG with an explicit cache directory; confirms dependency hashing and cache repair, not render speed",
    }
    result = (root / arguments.result).resolve()
    result.parent.mkdir(parents=True, exist_ok=True)
    result.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

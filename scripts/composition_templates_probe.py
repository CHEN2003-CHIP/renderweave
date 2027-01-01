#!/usr/bin/env python3
"""Verify scoped multi-file composition templates, schedules and cache invalidation."""

from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import subprocess
import time
from pathlib import Path

import numpy as np
from PIL import Image


def solid_tile(color: tuple[int, int, int]) -> Image.Image:
    return Image.new("RGB", (32, 32), color)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument("--gsap", default="target/e2e/gsap.min.js")
    parser.add_argument("--output-dir", default="target/evidence/compositions")
    parser.add_argument("--result", default="docs/results/composition-templates.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    ffmpeg = (root / arguments.ffmpeg).resolve()
    gsap = (root / arguments.gsap).resolve()
    output_dir = (root / arguments.output_dir).resolve()
    if output_dir.exists():
        shutil.rmtree(output_dir)
    project = output_dir / "project"
    (project / "compositions").mkdir(parents=True)
    (project / "assets").mkdir()
    for required in (cli, ffmpeg, gsap):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")
    shutil.copyfile(gsap, project / "gsap.min.js")
    solid_tile((220, 40, 40)).save(project / "assets/tile.png")

    (project / "compositions/card.html").write_text(
        """<template>
        <style>
          #root{position:absolute;inset:0;background-image:url('../assets/tile.png');background-repeat:repeat;background-size:32px 32px}
          #title{position:absolute;left:10px;top:28px;color:#fff;font:22px sans-serif;opacity:0}
        </style>
        <div id="root" data-composition-id="card" data-width="160" data-height="90">
          <div id="title">CARD</div>
        </div>
        <script>
          const tl=gsap.timeline({paused:true});
          tl.fromTo('#title',{x:-40,opacity:0},{x:0,opacity:1,duration:0.4,ease:'none'},0);
          window.__timelines=window.__timelines||{};
          window.__timelines['card']=tl;
          tl.seek(0);
        </script>
        </template>""",
        encoding="utf-8",
    )
    (project / "compositions/final.html").write_text(
        """<template>
        <style>
          #root{position:absolute;inset:0;background:#20c850}
          #label{position:absolute;left:28px;top:30px;color:#fff;font:24px sans-serif;opacity:0}
        </style>
        <div id="root" data-composition-id="final" data-width="160" data-height="90">
          <div id="label">DONE</div>
        </div>
        <script>
          const tl=gsap.timeline({paused:true});
          tl.fromTo('#label',{opacity:0},{opacity:1,duration:0.4,ease:'none'},0);
          window.__timelines=window.__timelines||{};
          window.__timelines['final']=tl;
          tl.seek(0);
        </script>
        </template>""",
        encoding="utf-8",
    )
    (project / "index.html").write_text(
        """<!doctype html><html><head><meta charset="utf-8"><script src="gsap.min.js"></script><style>
        html,body{margin:0;width:160px;height:90px;overflow:hidden;background:#101820}
        #root{position:relative;width:160px;height:90px;overflow:hidden}
        </style></head><body>
        <div id="root" data-composition-id="main" data-duration="3" data-fps="5" data-width="160" data-height="90">
          <div id="first" data-composition-id="card" data-composition-src="compositions/card.html" data-start="0" data-duration="1"></div>
          <div id="second" data-composition-id="card" data-composition-src="compositions/card.html" data-start="1" data-duration="1"></div>
          <div id="last" data-composition-id="final" data-composition-src="compositions/final.html" data-start="2" data-duration="1"></div>
        </div>
        <script>const main=gsap.timeline({paused:true});window.__timelines={main};window.__timelines.main=main;</script>
        </body></html>""",
        encoding="utf-8",
    )
    render_cache = output_dir / "render-cache"

    def render(name: str, *, use_cache: bool):
        output = output_dir / f"{name}.mp4"
        command = [
            str(cli),
            "render-web",
            "--input",
            str(project / "index.html"),
            "--output",
            str(output),
            "--width",
            "160",
            "--height",
            "90",
            "--fps",
            "5",
            "--frames",
            "15",
            "--ffmpeg",
            str(ffmpeg),
        ]
        if use_cache:
            command[-2:-2] = ["--cache-dir", str(render_cache)]
        started = time.perf_counter()
        completed = subprocess.run(
            command, capture_output=True, text=True, timeout=60
        )
        return completed, output, (time.perf_counter() - started) * 1000

    def inspect(output: Path):
        digest = hashlib.sha256(output.read_bytes()).hexdigest()
        raw = subprocess.check_output(
            [
                str(ffmpeg),
                "-v",
                "error",
                "-i",
                str(output),
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "-",
            ],
            timeout=30,
        )
        frames = np.frombuffer(raw, dtype=np.uint8).reshape(-1, 90, 160, 3)
        backgrounds = [frame[80, 140].tolist() for frame in frames]
        bright_counts = [
            int(np.sum(np.all(frame > 220, axis=2))) for frame in frames
        ]
        return digest, backgrounds, bright_counts, frames

    cold, cold_output, cold_wall = render("cold", use_cache=True)
    if cold.returncode != 0:
        raise RuntimeError(f"composition render failed: {cold.stderr}")
    cold_receipt = json.loads(cold.stdout)
    cold_hash, cold_backgrounds, cold_bright, cold_frames = inspect(cold_output)
    warm, warm_output, warm_wall = render("warm", use_cache=True)
    if warm.returncode != 0:
        raise RuntimeError(f"warm composition render failed: {warm.stderr}")
    warm_receipt = json.loads(warm.stdout)
    warm_hash, _, _, _ = inspect(warm_output)

    solid_tile((240, 190, 30)).save(project / "assets/tile.png")
    changed, changed_output, changed_wall = render("changed", use_cache=True)
    if changed.returncode != 0:
        raise RuntimeError(f"changed composition render failed: {changed.stderr}")
    changed_receipt = json.loads(changed.stdout)
    changed_hash, changed_backgrounds, _, changed_frames = inspect(changed_output)

    def near(pixel: list[int], expected: tuple[int, int, int]) -> bool:
        return all(abs(pixel[index] - expected[index]) < 10 for index in range(3))

    frame_diff = float(
        np.mean(
            np.abs(
                cold_frames[2].astype(np.int16)
                - cold_frames[7].astype(np.int16)
            )
        )
    )
    checks = {
        "cold_success": cold.returncode == 0,
        "warm_cache_hit": bool(warm_receipt["artifact_cache_hit"]),
        "warm_hash_identical": warm_hash == cold_hash,
        "first_instance_red": all(
            near(pixel, (220, 40, 40)) for pixel in cold_backgrounds[:5]
        ),
        "second_instance_red": all(
            near(pixel, (220, 40, 40)) for pixel in cold_backgrounds[5:10]
        ),
        "final_instance_green": all(
            near(pixel, (32, 200, 80)) for pixel in cold_backgrounds[10:]
        ),
        "title_hidden_at_local_zero": cold_bright[0] < 20 and cold_bright[5] < 20,
        "title_visible_at_local_400ms": cold_bright[2] > 100 and cold_bright[7] > 100,
        "reused_scene_instances_visually_match": frame_diff < 3.0,
        "relative_png_change_invalidates_cache": (
            not changed_receipt["artifact_cache_hit"] and changed_hash != cold_hash
        ),
        "relative_png_change_updates_pixels": all(
            near(pixel, (240, 190, 30)) for pixel in changed_backgrounds[:10]
        )
        and all(near(pixel, (32, 200, 80)) for pixel in changed_backgrounds[10:]),
    }
    if not all(checks.values()):
        raise RuntimeError(
            f"composition checks failed: {json.dumps(checks)}; backgrounds={cold_backgrounds}; bright={cold_bright}; diff={frame_diff}"
        )

    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.composition-templates-probe.v1",
        "cli": arguments.cli,
        "checks": checks,
        "cold": {
            "receipt": cold_receipt,
            "sha256": cold_hash,
            "backgrounds": cold_backgrounds,
            "bright_pixel_counts": cold_bright,
            "external_wall_ms": cold_wall,
        },
        "warm": {
            "receipt": warm_receipt,
            "sha256": warm_hash,
            "external_wall_ms": warm_wall,
        },
        "scene_asset_change": {
            "receipt": changed_receipt,
            "sha256": changed_hash,
            "backgrounds": changed_backgrounds,
            "external_wall_ms": changed_wall,
        },
        "reused_scene_frame_mean_abs_diff": frame_diff,
        "scope_contract": {
            "instances": [
                {"host": "first", "source": "compositions/card.html", "start": 0, "duration": 1},
                {"host": "second", "source": "compositions/card.html", "start": 1, "duration": 1},
                {"host": "last", "source": "compositions/final.html", "start": 2, "duration": 1},
            ],
            "timeline_keys": ["first", "second", "last"],
            "relative_scene_asset": "../assets/tile.png -> assets/tile.png",
            "fps": 5,
            "frames": 15,
        },
        "boundary": "Verified local root-to-scene templates, repeated scene reuse, ID/CSS/GSAP selector scoping, inline classic scene scripts, host-local timeline seeking, visibility windows, relative markup/CSS assets and cache hashing. Nested compositions, scene external scripts, variable substitution, class-selector scoping, SVGs with internal references and arbitrary DOM APIs inside scene scripts are not claimed.",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

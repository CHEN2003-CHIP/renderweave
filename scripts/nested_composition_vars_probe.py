#!/usr/bin/env python3
"""Verify nested composition windows and per-mount variable binding."""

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


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument("--gsap", default="target/e2e/gsap.min.js")
    parser.add_argument("--output-dir", default="target/evidence/nested-compositions")
    parser.add_argument("--result", default="docs/results/nested-composition-vars.json")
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
    Image.new("RGB", (24, 24), (240, 40, 240)).save(project / "assets/badge-a.png")
    Image.new("RGB", (24, 24), (40, 220, 240)).save(project / "assets/badge-b.png")

    (project / "compositions/inner.html").write_text(
        """<template>
        <style>
          #root{position:absolute;left:0;bottom:0;width:100%;height:24px;background:var(--nested_color)}
          #caption{position:absolute;left:8px;top:3px;color:#fff;font:14px sans-serif;opacity:0}
        </style>
        <div id="root" data-composition-id="inner" data-width="160" data-height="90">
          <div id="caption" data-var-text="caption">DEFAULT</div>
        </div>
        <script>
          const variables=window.__hyperframes.getVariables();
          if(!variables.caption||!variables.nested_color)throw new Error('inner variables missing');
          const tl=gsap.timeline({paused:true});
          tl.fromTo('#caption',{y:5,opacity:0},{y:0,opacity:1,duration:0.4,ease:'none'},0);
          window.__timelines=window.__timelines||{};
          window.__timelines['inner']=tl;
          tl.seek(0);
        </script>
        </template>""",
        encoding="utf-8",
    )
    (project / "compositions/outer.html").write_text(
        """<template>
        <style>
          #root{position:absolute;inset:0;background:var(--brand)}
          #badge{position:absolute;left:2px;top:2px;width:20px;height:20px;display:block}
          #stamp{position:absolute;left:34px;top:18px;color:#fff;font:24px sans-serif;opacity:0}
          #nested{data-start:0.5}
        </style>
        <div id="root" data-composition-id="outer" data-width="160" data-height="90">
          <img id="badge" data-var-src="badge" src="fallback.png">
          <div id="stamp" data-var-text="headline">DEFAULT</div>
          <div id="nested" data-composition-id="inner" data-composition-src="inner.html" data-start="0.5" data-duration="1"></div>
        </div>
        <script>
          const variables=window.__hyperframes.getVariables();
          if(!variables.headline||variables.brand!=='#ff8a00'&&variables.brand!=='#00a0ff')throw new Error('outer variables missing');
          const tl=gsap.timeline({paused:true});
          tl.fromTo('#stamp',{x:-25,opacity:0},{x:0,opacity:1,duration:0.4,ease:'none'},0);
          window.__timelines=window.__timelines||{};
          window.__timelines['outer']=tl;
          tl.seek(0);
        </script>
        </template>""",
        encoding="utf-8",
    )
    (project / "index.html").write_text(
        """<!doctype html><html data-composition-variables='[{"id":"headline","default":"DEFAULT"},{"id":"brand","default":"#808080"},{"id":"badge","default":"fallback.png"},{"id":"caption","default":"DEFAULT"},{"id":"nested_color","default":"#202020"}]'><head><meta charset="utf-8"><script src="gsap.min.js"></script><style>
        html,body{margin:0;width:160px;height:90px;overflow:hidden;background:#101820}
        #root{position:relative;width:160px;height:90px;overflow:hidden}
        </style></head><body>
        <div id="root" data-composition-id="main" data-duration="3" data-fps="5" data-width="160" data-height="90">
          <div id="outer-a" data-composition-id="outer" data-composition-src="compositions/outer.html" data-start="0" data-duration="2" data-variable-values='{"headline":"ALPHA","brand":"#ff8a00","badge":"assets/badge-a.png","caption":"NESTED A","nested_color":"#402000"}'></div>
          <div id="outer-b" data-composition-id="outer" data-composition-src="compositions/outer.html" data-start="2" data-duration="1" data-variable-values='{"headline":"BETA","brand":"#00a0ff","badge":"assets/badge-b.png","caption":"NESTED B","nested_color":"#004060"}'></div>
        </div>
        <script>const main=gsap.timeline({paused:true});window.__timelines={main};window.__timelines.main=main;
        for(const text of ['ALPHA','BETA','NESTED A','NESTED B'])if(!document.body.textContent.includes(text))throw new Error('variable text missing '+text);
        </script></body></html>""",
        encoding="utf-8",
    )

    output = output_dir / "output.mp4"
    started = time.perf_counter()
    completed = subprocess.run(
        [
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
        ],
        capture_output=True,
        text=True,
        timeout=60,
    )
    wall_ms = (time.perf_counter() - started) * 1000
    if completed.returncode != 0:
        raise RuntimeError(f"nested composition render failed: {completed.stderr}")
    receipt = json.loads(completed.stdout)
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
    brand = [frame[50, 140].tolist() for frame in frames]
    badge = [frame[12, 12].tolist() for frame in frames]
    nested = [frame[80, 140].tolist() for frame in frames]
    nested_bright = [int(np.sum(frame[64:89, :, :])) for frame in frames]

    def near(pixel: list[int], expected: tuple[int, int, int]) -> bool:
        return all(abs(pixel[index] - expected[index]) < 12 for index in range(3))

    checks = {
        "outer_brand_a": all(near(pixel, (255, 138, 0)) for pixel in brand[:10]),
        "outer_brand_b": all(near(pixel, (0, 160, 255)) for pixel in brand[10:]),
        "badge_src_a": all(near(pixel, (240, 40, 240)) for pixel in badge[:10]),
        "badge_src_b": all(near(pixel, (40, 220, 240)) for pixel in badge[10:]),
        "nested_inactive_before_parent_local_500ms": all(
            not near(pixel, (64, 32, 0)) for pixel in nested[:3]
        )
        and all(near(pixel, (255, 138, 0)) for pixel in nested[:3]),
        "nested_a_visible_with_inherited_color": all(
            near(pixel, (64, 32, 0)) for pixel in nested[3:8]
        )
        and all(near(pixel, (255, 138, 0)) for pixel in nested[8:10]),
        "nested_b_starts_at_local_500ms": all(
            near(pixel, (0, 160, 255)) for pixel in nested[10:13]
        ),
        "nested_b_clipped_to_parent_end": all(
            near(pixel, (0, 64, 96)) for pixel in nested[13:15]
        ),
        "nested_caption_timeline_advances": nested_bright[13] < nested_bright[14],
        "output_hash_stable_on_repeat": False,
    }
    second = subprocess.run(
        [
            str(cli),
            "render-web",
            "--input",
            str(project / "index.html"),
            "--output",
            str(output_dir / "repeat.mp4"),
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
        ],
        capture_output=True,
        text=True,
        timeout=60,
    )
    checks["output_hash_stable_on_repeat"] = (
        second.returncode == 0
        and hashlib.sha256(output.read_bytes()).digest()
        == hashlib.sha256((output_dir / "repeat.mp4").read_bytes()).digest()
    )
    if not all(checks.values()):
        raise RuntimeError(
            f"nested composition checks failed: {json.dumps(checks)}; brand={brand}; badge={badge}; nested={nested}; bright={nested_bright}"
        )

    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.nested-composition-vars-probe.v1",
        "cli": arguments.cli,
        "checks": checks,
        "receipt": receipt,
        "sha256": hashlib.sha256(output.read_bytes()).hexdigest(),
        "brand_pixels": brand,
        "badge_pixels": badge,
        "nested_pixels": nested,
        "nested_caption_bright_counts": nested_bright,
        "external_wall_ms": wall_ms,
        "variables": {
            "outer_a": {
                "headline": "ALPHA",
                "brand": "#ff8a00",
                "badge": "assets/badge-a.png",
                "caption": "NESTED A",
                "nested_color": "#402000",
            },
            "outer_b": {
                "headline": "BETA",
                "brand": "#00a0ff",
                "badge": "assets/badge-b.png",
                "caption": "NESTED B",
                "nested_color": "#004060",
            },
        },
        "boundary": "Verified two-level local composition nesting, parent-window clipping, inherited variables, data-var-text, data-var-src, CSS var(), getVariables inside isolated inline scene scripts and nested local timeline timing. Recursion is bounded at eight levels with cycle rejection, but depths beyond two are not separately probed; dynamic DOM variable updates, class scoping and nested external scripts remain open.",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

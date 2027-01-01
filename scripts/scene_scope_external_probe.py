#!/usr/bin/env python3
"""Verify class/keyframe scoping and local external classic scene scripts."""

from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import subprocess
import time
from pathlib import Path

import numpy as np


def bounds(frame: np.ndarray, predicate) -> dict[str, int | None]:
    mask = predicate(frame)
    ys, xs = np.where(mask)
    if xs.size == 0:
        return {"count": 0, "min_x": None, "max_x": None}
    return {
        "count": int(xs.size),
        "min_x": int(xs.min()),
        "max_x": int(xs.max()),
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument("--gsap", default="target/e2e/gsap.min.js")
    parser.add_argument("--output-dir", default="target/evidence/scene-scope")
    parser.add_argument("--result", default="docs/results/scene-scope-external.json")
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
    for required in (cli, ffmpeg, gsap):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")
    shutil.copyfile(gsap, project / "gsap.min.js")

    (project / "compositions/kf-a.html").write_text(
        """<template><style>
        @keyframes slide{from{transform:translateX(0)}to{transform:translateX(20px)}}
        #root{position:absolute;inset:0;background:#101820}
        .mover{position:absolute;left:20px;top:20px;width:20px;height:20px;background:#20c850;transform:translateX(0);animation:slide 1s linear both}
        </style><div id="root"><div class="mover"></div></div></template>""",
        encoding="utf-8",
    )
    (project / "compositions/kf-b.html").write_text(
        """<template><style>
        @keyframes slide{from{transform:translateX(0)}to{transform:translateX(-20px)}}
        #root{position:absolute;inset:0;background:#101820}
        .mover{position:absolute;left:120px;top:20px;width:20px;height:20px;background:#f040e0;transform:translateX(0);animation:slide 1s linear both}
        </style><div id="root"><div class="mover"></div></div></template>""",
        encoding="utf-8",
    )
    (project / "compositions/action.js").write_text(
        """const variables=window.__hyperframes.getVariables();
        if(variables.color!=='#e03030'&&variables.color!=='#3070e0')throw new Error('external script variables missing');
        const tl=gsap.timeline({paused:true});
        tl.fromTo('.box',{x:-40},{x:0,duration:0.4,ease:'none'},0);
        window.__timelines=window.__timelines||{};
        window.__timelines['action']=tl;
        tl.seek(0);""",
        encoding="utf-8",
    )
    (project / "compositions/action.html").write_text(
        """<template><style>
        #root{position:absolute;inset:0;background:#101820}
        .box{position:absolute;left:70px;top:20px;width:20px;height:20px;background:var(--color)}
        </style><div id="root"><div class="box"></div></div><script src="action.js"></script></template>""",
        encoding="utf-8",
    )
    (project / "index.html").write_text(
        """<!doctype html><html><head><meta charset="utf-8"><script src="gsap.min.js"></script><style>
        html,body{margin:0;width:160px;height:90px;overflow:hidden;background:#101820}
        #root{position:relative;width:160px;height:90px;overflow:hidden}
        </style></head><body><div id="root" data-composition-id="main" data-duration="4" data-fps="5" data-width="160" data-height="90">
          <div id="kf-a" data-composition-src="compositions/kf-a.html" data-start="0" data-duration="1"></div>
          <div id="kf-b" data-composition-src="compositions/kf-b.html" data-start="1" data-duration="1"></div>
          <div id="action-a" data-composition-src="compositions/action.html" data-start="2" data-duration="1" data-variable-values='{"color":"#e03030"}'></div>
          <div id="action-b" data-composition-src="compositions/action.html" data-start="3" data-duration="1" data-variable-values='{"color":"#3070e0"}'></div>
        </div><script>window.__timelines={};window.__timelines.main=gsap.timeline({paused:true});</script></body></html>""",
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
            "20",
            "--ffmpeg",
            str(ffmpeg),
        ],
        capture_output=True,
        text=True,
        timeout=60,
    )
    wall_ms = (time.perf_counter() - started) * 1000
    if completed.returncode != 0:
        raise RuntimeError(f"scene scope render failed: {completed.stderr}")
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
    predicates = {
        "green": lambda f: (f[:, :, 1] > 170) & (f[:, :, 0] < 90) & (f[:, :, 2] < 120),
        "magenta": lambda f: (f[:, :, 0] > 180) & (f[:, :, 2] > 170) & (f[:, :, 1] < 100),
        "red": lambda f: (f[:, :, 0] > 180) & (f[:, :, 1] < 100) & (f[:, :, 2] < 100),
        "blue": lambda f: (f[:, :, 2] > 170) & (f[:, :, 0] < 100) & (f[:, :, 1] > 70),
    }
    tracked = {
        name: [bounds(frame, predicate) for frame in frames]
        for name, predicate in predicates.items()
    }
    green = tracked["green"]
    magenta = tracked["magenta"]
    red = tracked["red"]
    blue = tracked["blue"]
    checks = {
        "kf_a_starts_near_20": green[0]["count"] > 250 and 18 <= green[0]["min_x"] <= 23,
        "kf_a_scoped_positive_motion": green[4]["min_x"] > green[0]["min_x"] + 10,
        "kf_a_hidden_during_later_slots": all(bounds(frame, predicates["green"])["count"] == 0 for frame in frames[5:]),
        "kf_b_not_visible_in_first_slot": magenta[0]["count"] == 0,
        "kf_b_scoped_negative_motion": magenta[5]["count"] > 250
        and 118 <= magenta[5]["min_x"] <= 122
        and magenta[9]["min_x"] < magenta[5]["min_x"] - 10,
        "kf_b_hidden_during_action_slots": all(bounds(frame, predicates["magenta"])["count"] == 0 for frame in frames[10:]),
        "action_a_external_script_starts_at_30": red[10]["count"] > 250 and 28 <= red[10]["min_x"] <= 33,
        "action_a_reaches_70": red[12]["count"] > 250 and 68 <= red[12]["min_x"] <= 73,
        "action_b_external_script_starts_at_30": blue[15]["count"] > 250 and 28 <= blue[15]["min_x"] <= 33,
        "action_b_reaches_70": blue[17]["count"] > 250 and 68 <= blue[17]["min_x"] <= 73,
        "action_instances_scoped_without_overlap": all(red[index]["count"] == 0 for index in range(0, 10))
        and all(blue[index]["count"] == 0 for index in range(0, 15)),
    }
    if not all(checks.values()):
        raise RuntimeError(
            f"scene scope checks failed: {json.dumps(checks)}; tracked={json.dumps(tracked)}"
        )
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.scene-scope-external-probe.v1",
        "cli": arguments.cli,
        "checks": checks,
        "receipt": receipt,
        "sha256": hashlib.sha256(output.read_bytes()).hexdigest(),
        "tracked_bounds": tracked,
        "external_wall_ms": wall_ms,
        "boundary": "Verified scoped class selectors in CSS/GSAP strings, scoped @keyframes and animation names, and local external classic scene scripts inlined into isolated per-instance functions. Blitz starts a CSS animation when its hidden host becomes visible in this fixture, preserving local motion. External scene modules, remote scene scripts, async/defer ordering, source maps and dynamic class mutation remain open.",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

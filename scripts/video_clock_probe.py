#!/usr/bin/env python3
"""Verify script-visible video currentTime, duration and ended state per frame."""

from __future__ import annotations

import argparse
import json
import subprocess
import time
from pathlib import Path

import numpy as np


PAGE = """<!doctype html><html><head><style>
html,body{margin:0;width:100%;height:100%;background:#000;overflow:hidden}
video{position:absolute;left:0;top:0;width:64px;height:36px;display:block}
#green{position:absolute;left:80px;top:36px;width:0;height:10px;background:#22c55e}
#blue{position:absolute;left:0;top:48px;width:20px;height:0;background:#3b82f6}
#red{position:absolute;left:120px;top:48px;width:10px;height:10px;background:#ef4444;opacity:0}
</style></head><body>
<video id="clock" src="clip.mp4" muted data-start="0.2"></video>
<div id="green"></div><div id="blue"></div><div id="red"></div>
<script>
const video=document.getElementById('clock'),green=document.getElementById('green');
const blue=document.getElementById('blue'),red=document.getElementById('red');
let rejected=false; try { video.currentTime=-1; } catch (error) { rejected=error.name==='TypeError'; }
if (!rejected) throw new Error('negative currentTime was accepted');
let didSeek=false;
globalThis.__rw_set_time=seconds=>{
  if (seconds>=0.599 && !didSeek) { video.currentTime=0.5; didSeek=true; }
  green.style.width=Math.round(video.currentTime*100)+'px';
  blue.style.height=Math.round(video.duration*50)+'px';
  red.style.opacity=video.ended?'1':'0';
};
</script></body></html>"""


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument("--output-dir", default="target/evidence/video-clock")
    parser.add_argument("--result", default="docs/results/video-clock.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    ffmpeg = (root / arguments.ffmpeg).resolve()
    output_dir = (root / arguments.output_dir).resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    for required in (cli, ffmpeg):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")
    subprocess.run(
        [
            str(ffmpeg), "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi",
            "-i", "color=c=#ef4444:s=64x36:r=10:d=0.3", "-f", "lavfi", "-i",
            "color=c=#2563eb:s=64x36:r=10:d=0.3", "-filter_complex",
            "[0:v][1:v]concat=n=2:v=1:a=0,format=yuv420p[v]", "-map", "[v]", "-c:v",
            "libx264", "-preset", "ultrafast", "-crf", "10", "-g", "1", "-pix_fmt",
            "yuv420p", str(output_dir / "clip.mp4"),
        ],
        check=True,
        timeout=30,
    )
    page = output_dir / "page.html"
    page.write_text(PAGE, encoding="utf-8")
    video = output_dir / "output.mp4"
    started = time.perf_counter()
    receipt = json.loads(
        subprocess.run(
            [
                str(cli), "render-web", "--input", str(page), "--output", str(video),
                "--width", "160", "--height", "80", "--fps", "10", "--frames", "9",
                "--ffmpeg", str(ffmpeg),
            ],
            check=True,
            capture_output=True,
            text=True,
            timeout=60,
        ).stdout
    )
    wall_ms = (time.perf_counter() - started) * 1000
    raw = subprocess.check_output(
        [str(ffmpeg), "-v", "error", "-i", str(video), "-f", "rawvideo", "-pix_fmt", "rgb24", "-"],
        timeout=30,
    )
    frames = np.frombuffer(raw, dtype=np.uint8).reshape(-1, 80, 160, 3)
    observations = []
    for index, frame in enumerate(frames):
        green = frame[38, 80:150]
        green_width = int(np.sum((green[:, 1] > 120) & (green[:, 0] < 120)))
        blue = frame[48:78, 5]
        blue_height = int(np.sum((blue[:, 2] > 120) & (blue[:, 0] < 120)))
        red = frame[52, 125]
        ended = bool(red[0] > 120 and red[1] < 120)
        observations.append(
            {
                "frame": index,
                "time_s": index / 10,
                "current_time_width_px": green_width,
                "duration_height_px": blue_height,
                "ended": ended,
            }
        )
    expected_widths = [0, 0, 0, 10, 20, 30, 50, 60, 60]
    if len(frames) != 9:
        raise RuntimeError(f"unexpected frame count: {len(frames)}")
    if any(abs(row["current_time_width_px"] - expected) > 1 for row, expected in zip(observations, expected_widths)):
        raise RuntimeError(f"video currentTime did not drive layout: {observations}")
    if any(row["duration_height_px"] != 30 for row in observations):
        raise RuntimeError(f"video duration was not stable: {observations}")
    if [row["ended"] for row in observations] != [False] * 7 + [True, True]:
        raise RuntimeError(f"video ended state was incorrect: {observations}")
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "receipt": receipt,
        "external_wall_ms": wall_ms,
        "frames": observations,
        "script_seek_to_0_5s_at_timeline_0_6s": True,
        "negative_seek_rejected_with_type_error": True,
        "boundary": "One delayed 0.6s source and explicit 10fps samples; validates offline script seek followed by continued playback",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

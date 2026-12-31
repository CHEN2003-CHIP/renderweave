#!/usr/bin/env python3
"""Verify scripted video.src replacement, dimensions, clock reset and error events."""

from __future__ import annotations

import argparse
import json
import subprocess
import time
from pathlib import Path

import numpy as np


PAGE = """<!doctype html><html><head><style>
html,body{margin:0;width:100%;height:100%;background:#000;overflow:hidden}
#video{position:absolute;left:0;top:0;width:64px;height:40px}
#width{position:absolute;left:0;top:44px;height:8px;width:0;background:#facc15}
#clock{position:absolute;left:0;top:56px;height:8px;width:0;background:#3b82f6}
#error{position:absolute;left:70px;top:0;width:8px;height:8px;background:#d946ef;opacity:0}
</style></head><body><video id="video" src="a.mp4" muted data-start="0.1"></video>
<div id="width"></div><div id="clock"></div><div id="error"></div><script>
const video=document.getElementById('video'),width=document.getElementById('width');
const clock=document.getElementById('clock'),errorBox=document.getElementById('error');
let failed=false,swapped=false,errors=0; video.addEventListener('error',()=>errors++);
globalThis.__rw_set_time=seconds=>{
  if(seconds>=0.199&&!failed){video.src='missing.mp4';failed=true;}
  if(seconds>=0.399&&!swapped){video.src='b.mp4';swapped=true;}
  width.style.width=video.videoWidth+'px';
  clock.style.width=Math.round(video.currentTime*100)+'px';
  errorBox.style.opacity=errors>0?'1':'0';
};
</script></body></html>"""


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument("--output-dir", default="target/evidence/video-swap")
    parser.add_argument("--result", default="docs/results/video-source-swap.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    ffmpeg = (root / arguments.ffmpeg).resolve()
    output_dir = (root / arguments.output_dir).resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    for required in (cli, ffmpeg):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")
    for name, color, size, duration in [
        ("a.mp4", "#ef4444", "64x36", "0.6"),
        ("b.mp4", "#22c55e", "48x30", "0.4"),
    ]:
        subprocess.run(
            [
                str(ffmpeg), "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi",
                "-i", f"color=c={color}:s={size}:r=10:d={duration}", "-c:v", "libx264",
                "-preset", "ultrafast", "-crf", "10", "-g", "1", "-pix_fmt", "yuv420p",
                str(output_dir / name),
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
                "--width", "80", "--height", "70", "--fps", "10", "--frames", "7",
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
    frames = np.frombuffer(raw, dtype=np.uint8).reshape(-1, 70, 80, 3)
    observations = []
    for index, frame in enumerate(frames):
        center = frame[10, 10]
        class_name = "red" if center[0] > 180 and center[1] < 120 else "green" if center[1] > 150 and center[0] < 120 else "black"
        yellow = frame[47, :70]
        blue = frame[59, :70]
        observations.append(
            {
                "frame": index,
                "time_s": index / 10,
                "video_color": class_name,
                "video_width_px": int(np.sum((yellow[:, 0] > 150) & (yellow[:, 1] > 120) & (yellow[:, 2] < 100))),
                "current_time_px": int(np.sum((blue[:, 2] > 150) & (blue[:, 0] < 130))),
                "error_event": bool(frame[3, 73][0] > 120 and frame[3, 73][2] > 120),
            }
        )
    colors = [row["video_color"] for row in observations]
    widths = [row["video_width_px"] for row in observations]
    clock = [row["current_time_px"] for row in observations]
    errors = [row["error_event"] for row in observations]
    if len(frames) != 7 or colors != ["black", "red", "red", "red", "green", "green", "green"]:
        raise RuntimeError(f"video source visuals mismatch: {colors}")
    if widths != [64, 64, 64, 64, 48, 48, 48]:
        raise RuntimeError(f"videoWidth did not update after source replacement: {widths}")
    if clock != [0, 0, 10, 20, 30, 40, 40]:
        raise RuntimeError(f"currentTime did not reset and continue after swap: {clock}")
    if errors != [False, False, False, True, True, True, True]:
        raise RuntimeError(f"error event sequence mismatch: {errors}")
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "receipt": receipt,
        "external_wall_ms": wall_ms,
        "frames": observations,
        "invalid_source_preserved_existing_widget_until_valid_swap": True,
        "boundary": "Two tiny local solid-color H.264 clips; dynamic video replacement updates visuals/dimensions/clock, while offline HTML audio still follows static markup",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

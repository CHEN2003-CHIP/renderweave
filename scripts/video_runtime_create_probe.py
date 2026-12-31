#!/usr/bin/env python3
"""Verify a script-created and appended video element becomes a Rust layer."""

from __future__ import annotations

import argparse
import json
import subprocess
import time
from pathlib import Path

import numpy as np


PAGE = """<!doctype html><html><head><style>
html,body{margin:0;width:100%;height:100%;background:#000;overflow:hidden}
#clock{position:absolute;left:0;top:44px;height:8px;width:0;background:#3b82f6}
#width{position:absolute;left:0;top:56px;height:8px;width:0;background:#facc15}
</style></head><body><div id="clock"></div><div id="width"></div><script>
const video=document.createElement('video'); video.muted=true;
let metadata=0,canplay=0,loaded=0;
video.addEventListener('loadedmetadata',()=>metadata++);
video.addEventListener('canplay',()=>canplay++);
video.addEventListener('load',()=>loaded++);
video.src='a.mp4'; video.style.cssText='position:absolute;left:0;top:0;width:64px;height:40px';
document.body.appendChild(video);
const clock=document.getElementById('clock'),width=document.getElementById('width');
globalThis.__rw_set_time=seconds=>{
  if(metadata!==1||canplay!==1||loaded!==1||video.videoWidth!==64)throw new Error('runtime video metadata failed');
  if(seconds>=0.199&&video.currentTime<0.4)video.currentTime=0.4;
  clock.style.width=Math.round(video.currentTime*100)+'px'; width.style.width=video.videoWidth+'px';
};
</script></body></html>"""


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument("--output-dir", default="target/evidence/video-runtime")
    parser.add_argument("--result", default="docs/results/video-runtime-create.json")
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
            "-i", "color=c=#ef4444:s=64x36:r=10:d=0.6", "-c:v", "libx264",
            "-preset", "ultrafast", "-crf", "10", "-g", "1", "-pix_fmt",
            "yuv420p", str(output_dir / "a.mp4"),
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
                "--width", "80", "--height", "70", "--fps", "10", "--frames", "5",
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
        blue = frame[47, :70]
        yellow = frame[59, :70]
        center = frame[10, 10]
        observations.append(
            {
                "time_s": index / 10,
                "video_red": bool(center[0] > 180 and center[1] < 120),
                "clock_px": int(np.sum((blue[:, 2] > 150) & (blue[:, 0] < 130))),
                "reported_width_px": int(np.sum((yellow[:, 0] > 150) & (yellow[:, 1] > 120) & (yellow[:, 2] < 100))),
            }
        )
    clocks = [row["clock_px"] for row in observations]
    widths = [row["reported_width_px"] for row in observations]
    if len(frames) != 5 or not all(row["video_red"] for row in observations):
        raise RuntimeError(f"runtime-created video did not render: {observations}")
    if clocks != [0, 10, 40, 50, 60] or widths != [64] * 5:
        raise RuntimeError(f"runtime-created video state mismatch: {observations}")
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "receipt": receipt,
        "external_wall_ms": wall_ms,
        "frames": observations,
        "metadata_canplay_load_events_each_fired_once": True,
        "boundary": "One script-created video appended to an initially video-free document; audio remixing for runtime-created sources remains open",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

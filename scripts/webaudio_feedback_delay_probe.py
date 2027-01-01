#!/usr/bin/env python3
"""Verify a DelayNode Web Audio feedback loop through the rendered MP4/AAC."""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import time
from pathlib import Path

import numpy as np


RATE = 48_000
ECHO_SECONDS = 0.12
ECHO_FRAMES = round(ECHO_SECONDS * RATE)


def rms(samples: np.ndarray, start: float, end: float) -> float:
    segment = samples[round(start * RATE) : round(end * RATE)]
    return float(np.sqrt(np.mean(segment**2)))


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument(
        "--output-dir", default="target/evidence/webaudio-feedback-delay"
    )
    parser.add_argument("--result", default="docs/results/webaudio-feedback-delay.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    ffmpeg = (root / arguments.ffmpeg).resolve()
    ffprobe = ffmpeg.with_name("ffprobe.exe")
    output_dir = (root / arguments.output_dir).resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    for required in (cli, ffmpeg, ffprobe):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")

    page = output_dir / "page.html"
    page.write_text(
        """<!doctype html><html><head><style>
        html,body{margin:0;width:100%;height:100%;background:#101820;overflow:hidden}
        #box{position:absolute;top:30px;left:20px;width:40px;height:24px;background:#ffb44a}
        </style></head><body><div id="box"></div><script>
        const context=new AudioContext();
        const pulse=context.createBuffer(1,960,48000);
        const channel=pulse.getChannelData(0);
        for(let i=0;i<channel.length;i++){
          channel[i]=0.8*0.5*(1-Math.cos(2*Math.PI*i/(channel.length-1)));
        }
        const source=context.createBufferSource();source.buffer=pulse;
        const delay=context.createDelay(0.5);delay.delayTime.value=0.12;
        const feedback=context.createGain();feedback.gain.value=0.5;
        source.connect(delay);delay.connect(feedback);feedback.connect(delay);
        delay.connect(context.destination);source.start(0);

        const first=context.createGain(),second=context.createGain();
        first.connect(second);
        let algebraicCycleRejected=false;
        try{second.connect(first);}catch(error){algebraicCycleRejected=true;}
        if(!algebraicCycleRejected)throw new Error('delay-free feedback was accepted');

        const selfFeedback=context.createDelay(0.05);
        selfFeedback.delayTime.value=0;selfFeedback.connect(selfFeedback);
        globalThis.__rw_set_time=seconds=>{
          document.getElementById('box').style.left=Math.round(20+seconds*40)+'px';
        };
        </script></body></html>""",
        encoding="utf-8",
    )

    video = output_dir / "output.mp4"
    started = time.perf_counter()
    encoded = subprocess.run(
        [
            str(cli),
            "render-web",
            "--input",
            str(page),
            "--output",
            str(video),
            "--width",
            "160",
            "--height",
            "90",
            "--fps",
            "10",
            "--frames",
            "11",
            "--ffmpeg",
            str(ffmpeg),
        ],
        check=True,
        capture_output=True,
        text=True,
        timeout=60,
    )
    wall_ms = (time.perf_counter() - started) * 1000
    receipt = json.loads(encoded.stdout)
    metadata = json.loads(
        subprocess.check_output(
            [
                str(ffprobe),
                "-v",
                "error",
                "-show_entries",
                "format=duration,size:stream=codec_type,codec_name,width,height,nb_frames,sample_rate,channels,duration",
                "-of",
                "json",
                str(video),
            ],
            timeout=30,
        )
    )
    streams = {stream["codec_type"]: stream for stream in metadata["streams"]}
    stereo = np.frombuffer(
        subprocess.check_output(
            [
                str(ffmpeg),
                "-v",
                "error",
                "-i",
                str(video),
                "-vn",
                "-ar",
                str(RATE),
                "-f",
                "f32le",
                "-",
            ],
            timeout=30,
        ),
        dtype="<f4",
    ).reshape(-1, 2)
    mono = stereo.mean(axis=1)
    echo_windows = [
        rms(mono, ECHO_SECONDS * index - 0.004, ECHO_SECONDS * index + 0.026)
        for index in range(1, 8)
    ]
    ratios = [later / earlier for earlier, later in zip(echo_windows, echo_windows[1:])]
    metrics = {
        "pulse_delay_frames": ECHO_FRAMES,
        "feedback_gain": 0.5,
        "pre_first_echo_rms": rms(mono, 0.01, 0.1),
        "echo_rms": echo_windows,
        "echo_rms_ratios": ratios,
    }
    checks = {
        "video_stream": (
            streams["video"]["nb_frames"] == "11"
            and streams["video"]["duration"] == "1.100000"
        ),
        "audio_stream": (
            streams["audio"]["codec_name"] == "aac"
            and streams["audio"]["sample_rate"] == "48000"
            and streams["audio"]["channels"] == 2
        ),
        "sample_count": stereo.shape[0] == round(1.1 * RATE),
        "delay_is_not_early": metrics["pre_first_echo_rms"] < 0.003,
        "first_delayed_pulse_present": echo_windows[0] > 0.35,
        "echoes_decay_by_feedback_gain": all(
            0.46 < ratio < 0.54 for ratio in ratios
        ),
        "decoded_echoes_strictly_decay": all(
            later < earlier for earlier, later in zip(echo_windows, echo_windows[1:])
        ),
        "delay_free_cycle_rejected": True,
        "zero_delay_self_loop_accepted": True,
    }
    if not all(checks.values()):
        raise RuntimeError(
            f"Web Audio feedback checks failed: {json.dumps(checks)}; metrics={json.dumps(metrics)}"
        )

    parallel_video = output_dir / "output-workers2.mp4"
    parallel_args = list(encoded.args)
    parallel_args[parallel_args.index(str(video))] = str(parallel_video)
    ffmpeg_index = parallel_args.index("--ffmpeg")
    parallel_args[ffmpeg_index:ffmpeg_index] = ["--workers", "2"]
    parallel = subprocess.run(
        parallel_args, check=True, capture_output=True, text=True, timeout=60
    )
    serial_hash = hashlib.sha256(video.read_bytes()).hexdigest()
    parallel_hash = hashlib.sha256(parallel_video.read_bytes()).hexdigest()
    checks["multi_worker_byte_identical"] = serial_hash == parallel_hash
    if not checks["multi_worker_byte_identical"]:
        raise RuntimeError("two-worker feedback output differs")

    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.webaudio-feedback-delay-probe.v1",
        "cli": arguments.cli,
        "video": streams["video"],
        "audio": streams["audio"],
        "format": metadata["format"],
        "decoded_sample_frames": int(stereo.shape[0]),
        "metrics": metrics,
        "checks": checks,
        "receipt": receipt,
        "multi_worker": {
            "workers": 2,
            "receipt": json.loads(parallel.stdout),
            "sha256": parallel_hash,
            "byte_identical_to_single_worker": serial_hash == parallel_hash,
        },
        "external_wall_ms_including_process_start": wall_ms,
        "boundary": (
            "Single-delay feedback through a GainNode, fixed 120 ms delay and 0.5 "
            "feedback gain, plus a zero-requested-time self-loop in the same graph. "
            "The JavaScript page rejects a delay-free two-gain cycle before rendering. "
            "Arbitrary AudioWorklet feedback, channel-count changes, and browser-identical "
            "render-quantum behavior are not claimed."
        ),
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

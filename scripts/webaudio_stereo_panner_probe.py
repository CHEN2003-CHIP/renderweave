#!/usr/bin/env python3
"""Verify mono/stereo StereoPannerNode behavior through rendered MP4/AAC."""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import time
from pathlib import Path

import numpy as np


RATE = 48_000


def amplitude(samples: np.ndarray, start: float, end: float, frequency: float) -> float:
    segment = samples[round(start * RATE) : round(end * RATE)]
    indices = np.arange(segment.size)
    return float(
        abs(np.sum(segment * np.exp(-2j * np.pi * frequency * indices / RATE)))
        * 2
        / segment.size
    )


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
        "--output-dir", default="target/evidence/webaudio-stereo-panner"
    )
    parser.add_argument(
        "--result", default="docs/results/webaudio-stereo-panner.json"
    )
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
        html,body{margin:0;width:100%;height:100%;background:#0b1722;overflow:hidden}
        #box{position:absolute;top:30px;left:20px;width:40px;height:24px;background:#65d6ad}
        </style></head><body><div id="box"></div><script>
        const context=new AudioContext();
        function mono(frequency,pan,start,stop){
          const oscillator=context.createOscillator(),gain=context.createGain(),panner=context.createStereoPanner();
          if(!(panner instanceof StereoPannerNode))throw new Error('StereoPannerNode type missing');
          oscillator.frequency.value=frequency;gain.gain.value=0.4;panner.pan.value=pan;
          oscillator.connect(gain).connect(panner).connect(context.destination);
          oscillator.start(start);oscillator.stop(stop);return panner;
        }
        mono(440,0,0.2,0.7);
        mono(660,-1,0.8,1.3);
        mono(880,1,1.4,1.9);
        const moving=mono(1100,-1,2.0,2.9);
        moving.pan.setValueAtTime(-1,2.0);moving.pan.linearRampToValueAtTime(1,2.8);

        const stereo=context.createBuffer(2,19200,48000);
        const left=stereo.getChannelData(0),right=stereo.getChannelData(1);
        for(let i=0;i<stereo.length;i++){
          const t=i/48000;left[i]=0.4*Math.sin(2*Math.PI*660*t);right[i]=0.2*Math.sin(2*Math.PI*1320*t);
        }
        function stereoAt(start,pan){
          const source=context.createBufferSource(),panner=context.createStereoPanner();
          source.buffer=stereo;panner.pan.value=pan;
          source.connect(panner).connect(context.destination);source.start(start);source.stop(start+0.4);
        }
        stereoAt(3.0,0);stereoAt(3.5,-1);stereoAt(4.0,1);

        const clamped=context.createStereoPanner();
        if(clamped.pan.value!==0)throw new Error('StereoPanner pan default drifted');
        clamped.pan.value=-2;if(clamped.pan.value!==-2)throw new Error('AudioParam stored value drifted');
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
            "46",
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
    left = stereo[:, 0]
    right = stereo[:, 1]
    metrics = {
        "mono_center_440hz_left": amplitude(left, 0.25, 0.65, 440),
        "mono_center_440hz_right": amplitude(right, 0.25, 0.65, 440),
        "mono_hard_left_660hz_left": amplitude(left, 0.85, 1.25, 660),
        "mono_hard_left_660hz_right": amplitude(right, 0.85, 1.25, 660),
        "mono_hard_right_880hz_left": amplitude(left, 1.45, 1.85, 880),
        "mono_hard_right_880hz_right": amplitude(right, 1.45, 1.85, 880),
        "automation_early_left_rms": rms(left, 2.05, 2.22),
        "automation_early_right_rms": rms(right, 2.05, 2.22),
        "automation_late_left_rms": rms(left, 2.58, 2.75),
        "automation_late_right_rms": rms(right, 2.58, 2.75),
        "stereo_center_left_660hz": amplitude(left, 3.05, 3.35, 660),
        "stereo_center_left_1320hz_crosstalk": amplitude(left, 3.05, 3.35, 1320),
        "stereo_center_right_660hz_crosstalk": amplitude(right, 3.05, 3.35, 660),
        "stereo_center_right_1320hz": amplitude(right, 3.05, 3.35, 1320),
        "stereo_hard_left_660hz": amplitude(left, 3.55, 3.85, 660),
        "stereo_hard_left_1320hz": amplitude(left, 3.55, 3.85, 1320),
        "stereo_hard_left_right_660hz_residual": amplitude(right, 3.55, 3.85, 660),
        "stereo_hard_left_right_1320hz_residual": amplitude(right, 3.55, 3.85, 1320),
        "stereo_hard_right_left_660hz_residual": amplitude(left, 4.05, 4.35, 660),
        "stereo_hard_right_left_1320hz_residual": amplitude(left, 4.05, 4.35, 1320),
        "stereo_hard_right_660hz": amplitude(right, 4.05, 4.35, 660),
        "stereo_hard_right_1320hz": amplitude(right, 4.05, 4.35, 1320),
    }
    early_power = (
        metrics["automation_early_left_rms"] ** 2
        + metrics["automation_early_right_rms"] ** 2
    )
    late_power = (
        metrics["automation_late_left_rms"] ** 2
        + metrics["automation_late_right_rms"] ** 2
    )
    metrics["automation_early_power"] = early_power
    metrics["automation_late_power"] = late_power
    checks = {
        "video_stream": (
            streams["video"]["nb_frames"] == "46"
            and streams["video"]["duration"] == "4.600000"
        ),
        "audio_stream": (
            streams["audio"]["codec_name"] == "aac"
            and streams["audio"]["sample_rate"] == "48000"
            and streams["audio"]["channels"] == 2
        ),
        "sample_count": stereo.shape[0] == round(4.6 * RATE),
        "mono_center_equal_power_left": abs(metrics["mono_center_440hz_left"] - 0.282843) < 0.025,
        "mono_center_equal_power_right": abs(metrics["mono_center_440hz_right"] - 0.282843) < 0.025,
        "mono_hard_left_in_left": abs(metrics["mono_hard_left_660hz_left"] - 0.4) < 0.025,
        "mono_hard_left_silences_right": metrics["mono_hard_left_660hz_right"] < 0.02,
        "mono_hard_right_in_right": abs(metrics["mono_hard_right_880hz_right"] - 0.4) < 0.025,
        "mono_hard_right_silences_left": metrics["mono_hard_right_880hz_left"] < 0.02,
        "automation_moves_left_near_start": metrics["automation_early_left_rms"] > 0.22,
        "automation_starts_near_left": metrics["automation_early_right_rms"] < 0.12,
        "automation_leaves_left_near_end": metrics["automation_late_left_rms"] < 0.15,
        "automation_reaches_right": metrics["automation_late_right_rms"] > 0.22,
        "automation_preserves_power": abs(early_power - late_power) < 0.02,
        "stereo_center_keeps_left_tone": abs(metrics["stereo_center_left_660hz"] - 0.4) < 0.025,
        "stereo_center_keeps_right_tone": abs(metrics["stereo_center_right_1320hz"] - 0.2) < 0.025,
        "stereo_center_keeps_channels_independent": (
            metrics["stereo_center_left_1320hz_crosstalk"] < 0.02
            and metrics["stereo_center_right_660hz_crosstalk"] < 0.02
        ),
        "stereo_hard_left_combines_both_inputs": (
            abs(metrics["stereo_hard_left_660hz"] - 0.4) < 0.025
            and abs(metrics["stereo_hard_left_1320hz"] - 0.2) < 0.025
        ),
        "stereo_hard_left_silences_right": (
            metrics["stereo_hard_left_right_660hz_residual"] < 0.02
            and metrics["stereo_hard_left_right_1320hz_residual"] < 0.02
        ),
        "stereo_hard_right_combines_both_inputs": (
            abs(metrics["stereo_hard_right_660hz"] - 0.4) < 0.025
            and abs(metrics["stereo_hard_right_1320hz"] - 0.2) < 0.025
        ),
        "stereo_hard_right_silences_left": (
            metrics["stereo_hard_right_left_660hz_residual"] < 0.02
            and metrics["stereo_hard_right_left_1320hz_residual"] < 0.02
        ),
    }
    if not all(checks.values()):
        raise RuntimeError(
            f"Web Audio StereoPanner checks failed: {json.dumps(checks)}; metrics={json.dumps(metrics)}"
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
        raise RuntimeError("two-worker StereoPanner output differs")

    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.webaudio-stereo-panner-probe.v1",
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
            "StereoPannerNode pan AudioParam on mono Oscillator/Gain inputs from -1 "
            "through +1, a sample-scheduled linear sweep, and a two-channel "
            "AudioBufferSource with distinct left/right tones at pan -1, 0 and +1. "
            "ChannelSplitter/Merger, PannerNode/HRTF, input layouts above two channels "
            "and browser-identical render-quantum behavior are not claimed."
        ),
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

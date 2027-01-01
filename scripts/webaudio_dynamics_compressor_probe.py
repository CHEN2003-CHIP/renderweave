#!/usr/bin/env python3
"""Verify DynamicsCompressor threshold and ratio in rendered MP4/AAC."""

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


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument(
        "--output-dir", default="target/evidence/webaudio-dynamics-compressor"
    )
    parser.add_argument(
        "--result", default="docs/results/webaudio-dynamics-compressor.json"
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
        html,body{margin:0;width:100%;height:100%;background:#111827;overflow:hidden}
        #box{position:absolute;top:30px;left:20px;width:40px;height:24px;background:#ef6f6c}
        </style></head><body><div id="box"></div><script>
        const context=new AudioContext();
        function source(start){
          const oscillator=context.createOscillator(),gain=context.createGain();
          oscillator.frequency.value=440;gain.gain.value=0.8;oscillator.start(start);oscillator.stop(start+0.6);
          oscillator.connect(gain);return gain;
        }
        source(0.2).connect(context.destination);
        function compressed(start,threshold,ratio){
          const compressor=context.createDynamicsCompressor(),input=source(start);
          if(!(compressor instanceof DynamicsCompressorNode)||compressor.channelCount!==2||compressor.channelCountMode!=='clamped-max')throw new Error('compressor defaults drifted');
          compressor.threshold.value=threshold;compressor.knee.value=0;compressor.ratio.value=ratio;compressor.attack.value=0.003;compressor.release.value=0.1;
          if(compressor.reduction!==0)throw new Error('compressor reduction did not start at zero');
          input.connect(compressor);compressor.connect(context.destination);return compressor;
        }
        compressed(1.2,0,20);
        compressed(2.2,-20,2);
        const hard=compressed(3.2,-20,20);
        if(hard.threshold.value!==-20||hard.ratio.value!==20||hard.attack.value!==0.003||hard.release.value!==0.1)throw new Error('compressor AudioParam getters drifted');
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
            "40",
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
    mono = stereo.mean(axis=1)
    metrics = {
        "bypass_440hz": amplitude(mono, 0.25, 0.75, 440),
        "threshold0_ratio20_440hz": amplitude(mono, 1.25, 1.75, 440),
        "threshold_minus20_ratio2_440hz": amplitude(mono, 2.25, 2.75, 440),
        "threshold_minus20_ratio20_440hz": amplitude(mono, 3.25, 3.75, 440),
        "ratio2_left_right_delta": float(
            abs(amplitude(left, 2.25, 2.75, 440) - amplitude(right, 2.25, 2.75, 440))
        ),
        "ratio20_left_right_delta": float(
            abs(amplitude(left, 3.25, 3.75, 440) - amplitude(right, 3.25, 3.75, 440))
        ),
    }
    checks = {
        "video_stream": (
            streams["video"]["nb_frames"] == "40"
            and streams["video"]["duration"] == "4.000000"
        ),
        "audio_stream": (
            streams["audio"]["codec_name"] == "aac"
            and streams["audio"]["sample_rate"] == "48000"
            and streams["audio"]["channels"] == 2
        ),
        "sample_count": stereo.shape[0] == round(4.0 * RATE),
        "bypass_amplitude": abs(metrics["bypass_440hz"] - 0.8) < 0.025,
        "zero_threshold_does_not_compress": abs(
            metrics["threshold0_ratio20_440hz"] - metrics["bypass_440hz"]
        )
        < 0.06,
        "ratio2_reduces_above_threshold_signal": (
            metrics["threshold_minus20_ratio2_440hz"]
            < metrics["bypass_440hz"] - 0.12
        ),
        "ratio20_reduces_more_than_ratio2": (
            metrics["threshold_minus20_ratio20_440hz"]
            < metrics["threshold_minus20_ratio2_440hz"] - 0.035
        ),
        "stereo_linked_gain_ratio2": metrics["ratio2_left_right_delta"] < 0.015,
        "stereo_linked_gain_ratio20": metrics["ratio20_left_right_delta"] < 0.015,
    }
    if not all(checks.values()):
        raise RuntimeError(
            f"Web Audio DynamicsCompressor checks failed: {json.dumps(checks)}; metrics={json.dumps(metrics)}"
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
        raise RuntimeError("two-worker DynamicsCompressor output differs")

    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.webaudio-dynamics-compressor-probe.v1",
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
            "DynamicsCompressorNode threshold, hard knee, ratio and attack/release "
            "parameters rendered to final AAC against a bypass reference. Chromium's "
            "six-millisecond look-ahead and envelope kernel structure are used with "
            "automatic makeup gain; manual makeupGain, sidechain input, exact browser "
            "sample parity and channel counts above two are not claimed."
        ),
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

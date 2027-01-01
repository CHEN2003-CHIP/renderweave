#!/usr/bin/env python3
"""Verify AudioNode-to-AudioParam modulation in final rendered AAC."""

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
        "--output-dir", default="target/evidence/webaudio-param-modulation"
    )
    parser.add_argument(
        "--result", default="docs/results/webaudio-param-modulation.json"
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
        html,body{margin:0;width:100%;height:100%;background:#101827;overflow:hidden}
        #box{position:absolute;top:30px;left:20px;width:40px;height:24px;background:#7dd3fc}
        </style></head><body><div id="box"></div><script>
        const context=new AudioContext();
        const carrier=context.createOscillator(),carrierGain=context.createGain();
        carrier.frequency.value=440;carrierGain.gain.value=0.5;
        carrier.connect(carrierGain);carrierGain.connect(context.destination);
        carrier.start(0.2);carrier.stop(0.9);
        function modulation(frequency,depth,start,stop,target){
          const oscillator=context.createOscillator(),gain=context.createGain();
          oscillator.frequency.value=frequency;gain.gain.value=depth;oscillator.connect(gain);
          if(gain.connect(target)!==undefined)throw new Error('AudioParam connection returned a value');
          oscillator.start(start);oscillator.stop(stop);
        }
        modulation(20,0.35,0.2,0.9,carrierGain.gain);
        modulation(40,0.15,0.2,0.9,carrierGain.gain);

        const tone=context.createOscillator(),panner=context.createStereoPanner();
        tone.frequency.value=1100;tone.connect(panner);panner.connect(context.destination);
        tone.start(1.1);tone.stop(1.7);
        const panControl=context.createConstantSource();panControl.offset.value=0.5;
        panControl.connect(panner.pan);panControl.start(1.1);panControl.stop(1.7);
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
            "19",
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
        "gain_modulation_400hz": amplitude(mono, 0.3, 0.8, 400),
        "gain_modulation_420hz": amplitude(mono, 0.3, 0.8, 420),
        "carrier_440hz": amplitude(mono, 0.3, 0.8, 440),
        "gain_modulation_460hz": amplitude(mono, 0.3, 0.8, 460),
        "gain_modulation_480hz": amplitude(mono, 0.3, 0.8, 480),
        "pan_modulated_1100hz_left": amplitude(left, 1.15, 1.65, 1100),
        "pan_modulated_1100hz_right": amplitude(right, 1.15, 1.65, 1100),
    }
    checks = {
        "video_stream": (
            streams["video"]["nb_frames"] == "19"
            and streams["video"]["duration"] == "1.900000"
        ),
        "audio_stream": (
            streams["audio"]["codec_name"] == "aac"
            and streams["audio"]["sample_rate"] == "48000"
            and streams["audio"]["channels"] == 2
        ),
        "sample_count": stereo.shape[0] == round(1.9 * RATE),
        "carrier_amplitude": abs(metrics["carrier_440hz"] - 0.5) < 0.025,
        "twenty_hz_upper_sideband": abs(metrics["gain_modulation_460hz"] - 0.175) < 0.025,
        "twenty_hz_lower_sideband": abs(metrics["gain_modulation_420hz"] - 0.175) < 0.025,
        "forty_hz_upper_sideband": abs(metrics["gain_modulation_480hz"] - 0.075) < 0.02,
        "forty_hz_lower_sideband": abs(metrics["gain_modulation_400hz"] - 0.075) < 0.02,
        "pan_control_attenuates_left": abs(
            metrics["pan_modulated_1100hz_left"] - 0.382683
        )
        < 0.025,
        "pan_control_boosts_right": abs(
            metrics["pan_modulated_1100hz_right"] - 0.923880
        )
        < 0.025,
    }
    if not all(checks.values()):
        raise RuntimeError(
            f"Web Audio AudioParam modulation checks failed: {json.dumps(checks)}; metrics={json.dumps(metrics)}"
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
        raise RuntimeError("two-worker AudioParam modulation output differs")

    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.webaudio-param-modulation-probe.v1",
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
            "Two oscillator sources summed into a GainNode.gain AudioParam while a "
            "ConstantSource drives StereoPannerNode.pan. AudioParam modulation of feedback "
            "DelayNodes and self-modulation cycles are rejected by this slice; list-valued "
            "connect overloads and AudioWorklets remain open."
        ),
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

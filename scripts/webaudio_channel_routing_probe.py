#!/usr/bin/env python3
"""Verify ChannelSplitter/Merger ports and 5.1 downmix through final AAC."""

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
        "--output-dir", default="target/evidence/webaudio-channel-routing"
    )
    parser.add_argument(
        "--result", default="docs/results/webaudio-channel-routing.json"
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
        html,body{margin:0;width:100%;height:100%;background:#101526;overflow:hidden}
        #box{position:absolute;top:30px;left:20px;width:40px;height:24px;background:#7bc8ff}
        </style></head><body><div id="box"></div><script>
        const context=new AudioContext();
        const splitter=context.createChannelSplitter(),merger2=context.createChannelMerger(2);
        if(!(splitter instanceof ChannelSplitterNode)||splitter.numberOfInputs!==1||splitter.numberOfOutputs!==6)throw new Error('splitter defaults drifted');
        if(!(merger2 instanceof ChannelMergerNode)||merger2.numberOfInputs!==2||merger2.numberOfOutputs!==1)throw new Error('merger shape drifted');
        const stereo=context.createBuffer(2,24000,48000);
        const left=stereo.getChannelData(0),right=stereo.getChannelData(1);
        for(let i=0;i<stereo.length;i++){
          const t=i/48000;left[i]=0.4*Math.sin(2*Math.PI*660*t);right[i]=0.2*Math.sin(2*Math.PI*1320*t);
        }
        const source=context.createBufferSource(),port0ToRight=context.createGain(),port1ToLeft=context.createGain();
        source.buffer=stereo;port0ToRight.gain.value=0.5;port1ToLeft.gain.value=0.8;
        source.connect(splitter);splitter.connect(port0ToRight,0,0);splitter.connect(port1ToLeft,1,0);
        port0ToRight.connect(merger2,0,1);port1ToLeft.connect(merger2,0,0);merger2.connect(context.destination);
        source.start(0.2);source.stop(0.7);
        let badPortRejected=false;
        try{splitter.connect(port0ToRight,6,0);}catch(error){badPortRejected=true;}
        if(!badPortRejected)throw new Error('out-of-range output port was accepted');

        const merger6=context.createChannelMerger(6);
        const frequencies=[220,330,440,550,660,880];
        for(let port=0;port<6;port++){
          const oscillator=context.createOscillator(),gain=context.createGain();
          oscillator.frequency.value=frequencies[port];gain.gain.value=0.2;
          oscillator.connect(gain);gain.connect(merger6,0,port);
          oscillator.start(1.1);oscillator.stop(1.8);
        }
        merger6.connect(context.destination);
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
            "24",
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
        "matrix_left_1320hz_from_splitter_port1": amplitude(left, 0.25, 0.65, 1320),
        "matrix_left_660hz_residual": amplitude(left, 0.25, 0.65, 660),
        "matrix_right_660hz_from_splitter_port0": amplitude(right, 0.25, 0.65, 660),
        "matrix_right_1320hz_residual": amplitude(right, 0.25, 0.65, 1320),
    }
    layout_expectations = {
        "left": {
            "present": [(220, 0.2), (440, 0.141421), (660, 0.141421)],
            "absent": [330, 550, 880],
        },
        "right": {
            "present": [(330, 0.2), (440, 0.141421), (880, 0.141421)],
            "absent": [220, 550, 660],
        },
    }
    for channel_name, channel in (("left", left), ("right", right)):
        for frequency, _ in layout_expectations[channel_name]["present"]:
            metrics[f"layout_{channel_name}_{frequency}hz"] = amplitude(
                channel, 1.15, 1.75, frequency
            )
        for frequency in layout_expectations[channel_name]["absent"]:
            metrics[f"layout_{channel_name}_{frequency}hz_residual"] = amplitude(
                channel, 1.15, 1.75, frequency
            )

    checks = {
        "video_stream": (
            streams["video"]["nb_frames"] == "24"
            and streams["video"]["duration"] == "2.400000"
        ),
        "audio_stream": (
            streams["audio"]["codec_name"] == "aac"
            and streams["audio"]["sample_rate"] == "48000"
            and streams["audio"]["channels"] == 2
        ),
        "sample_count": stereo.shape[0] == round(2.4 * RATE),
        "splitter_port1_swapped_to_left": abs(
            metrics["matrix_left_1320hz_from_splitter_port1"] - 0.16
        )
        < 0.02,
        "matrix_left_rejects_port0_tone": metrics["matrix_left_660hz_residual"] < 0.02,
        "splitter_port0_swapped_to_right": abs(
            metrics["matrix_right_660hz_from_splitter_port0"] - 0.2
        )
        < 0.02,
        "matrix_right_rejects_port1_tone": metrics["matrix_right_1320hz_residual"] < 0.02,
    }
    for channel_name, channel_checks in layout_expectations.items():
        for frequency, expected in channel_checks["present"]:
            checks[f"layout_{channel_name}_{frequency}hz_expected"] = (
                abs(metrics[f"layout_{channel_name}_{frequency}hz"] - expected) < 0.02
            )
        for frequency in channel_checks["absent"]:
            checks[f"layout_{channel_name}_{frequency}hz_excluded"] = (
                metrics[f"layout_{channel_name}_{frequency}hz_residual"] < 0.02
            )
    if not all(checks.values()):
        raise RuntimeError(
            f"Web Audio channel-routing checks failed: {json.dumps(checks)}; metrics={json.dumps(metrics)}"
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
        raise RuntimeError("two-worker channel-routing output differs")

    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.webaudio-channel-routing-probe.v1",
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
            "One-to-six-channel ChannelSplitterNode and ChannelMergerNode with explicit "
            "output/input port connections, a swapped stereo matrix, and a six-channel "
            "front/center/LFE/surround merger downmixed to final stereo. Layout-preserving "
            "Gain and Delay paths are unit-tested through six channels. Counts above six, "
            "configurable AudioNode channel layouts, PannerNode/HRTF and AudioWorklets are "
            "not claimed."
        ),
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

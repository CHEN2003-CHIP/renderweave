#!/usr/bin/env python3
"""Verify AudioNode channelCount/mode/interpretation effects in final AAC."""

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
        "--output-dir", default="target/evidence/webaudio-node-layout"
    )
    parser.add_argument(
        "--result", default="docs/results/webaudio-node-layout.json"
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
        html,body{margin:0;width:100%;height:100%;background:#171225;overflow:hidden}
        #box{position:absolute;top:30px;left:20px;width:40px;height:24px;background:#f2a65a}
        </style></head><body><div id="box"></div><script>
        const context=new AudioContext();
        const stereo=context.createBuffer(2,24000,48000);
        const left=stereo.getChannelData(0),right=stereo.getChannelData(1);
        for(let i=0;i<stereo.length;i++){
          const t=i/48000;left[i]=0.4*Math.sin(2*Math.PI*660*t);right[i]=0.2*Math.sin(2*Math.PI*1320*t);
        }
        function play(gain,start){
          const source=context.createBufferSource();source.buffer=stereo;
          source.connect(gain);gain.connect(context.destination);source.start(start);source.stop(start+0.5);
        }
        const maxGain=context.createGain();
        if(maxGain.channelCount!==2||maxGain.channelCountMode!=='max'||maxGain.channelInterpretation!=='speakers')throw new Error('gain defaults drifted');
        maxGain.channelCount=1;play(maxGain,0.2);

        const clampedGain=context.createGain();clampedGain.channelCount=1;clampedGain.channelCountMode='clamped-max';play(clampedGain,0.9);
        const explicitGain=context.createGain();explicitGain.channelCount=1;explicitGain.channelCountMode='explicit';explicitGain.channelInterpretation='discrete';play(explicitGain,1.6);

        const constrained=context.createStereoPanner();let rejected=false;
        try{constrained.channelCountMode='max';}catch(error){rejected=error.name==='InvalidStateError';}
        if(!rejected)throw new Error('constrained channelCountMode was accepted');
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
            "23",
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
    cases = {
        "max_ignores_count1": (0.25, 0.65),
        "clamped_max_count1": (0.95, 1.35),
        "explicit_count1_discrete": (1.65, 2.05),
    }
    metrics = {}
    for name, (start, end) in cases.items():
        for channel_name, channel in (("left", left), ("right", right)):
            for frequency in (660, 1320):
                metrics[f"{name}_{channel_name}_{frequency}hz"] = amplitude(
                    channel, start, end, frequency
                )

    checks = {
        "video_stream": (
            streams["video"]["nb_frames"] == "23"
            and streams["video"]["duration"] == "2.300000"
        ),
        "audio_stream": (
            streams["audio"]["codec_name"] == "aac"
            and streams["audio"]["sample_rate"] == "48000"
            and streams["audio"]["channels"] == 2
        ),
        "sample_count": stereo.shape[0] == round(2.3 * RATE),
    }
    expected = {
        "max_ignores_count1": {
            "left": [(660, 0.4), (1320, 0.0)],
            "right": [(660, 0.0), (1320, 0.2)],
        },
        "clamped_max_count1": {
            "left": [(660, 0.2), (1320, 0.1)],
            "right": [(660, 0.2), (1320, 0.1)],
        },
        "explicit_count1_discrete": {
            "left": [(660, 0.4), (1320, 0.0)],
            "right": [(660, 0.4), (1320, 0.0)],
        },
    }
    for name, channels in expected.items():
        for channel_name, tones in channels.items():
            for frequency, target in tones:
                measured = metrics[f"{name}_{channel_name}_{frequency}hz"]
                key = f"{name}_{channel_name}_{frequency}hz_" + (
                    "present" if target else "excluded"
                )
                checks[key] = abs(measured - target) < 0.02
    if not all(checks.values()):
        raise RuntimeError(
            f"Web Audio node-layout checks failed: {json.dumps(checks)}; metrics={json.dumps(metrics)}"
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
        raise RuntimeError("two-worker node-layout output differs")

    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.webaudio-node-layout-probe.v1",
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
            "GainNode channelCount/mode/interpretation combinations rendered to final "
            "stereo AAC: max ignores count, clamped-max downmixes stereo to one speaker-"
            "interpreted channel, and explicit plus discrete selects that channel without "
            "mixing. Unit PCM tests additionally cover StereoPanner, ChannelMerger and "
            "AudioDestination interpretation plus node-specific constraints. Channel "
            "counts above six and configurable Destination channel count remain unsupported."
        ),
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

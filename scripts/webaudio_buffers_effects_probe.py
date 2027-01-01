#!/usr/bin/env python3
"""Verify AudioBufferSource, fractional-rate playback, Delay and Biquad nodes."""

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
        "--output-dir", default="target/evidence/webaudio-buffers-effects"
    )
    parser.add_argument(
        "--result", default="docs/results/webaudio-buffers-effects.json"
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
        html,body{margin:0;width:100%;height:100%;background:#08121c;overflow:hidden}
        #box{position:absolute;top:30px;left:20px;width:40px;height:24px;background:#58d9ff}
        </style></head><body><div id="box"></div><script>
        const ctx=new AudioContext();

        const buffer=ctx.createBuffer(2,19200,48000);
        const left=buffer.getChannelData(0),right=buffer.getChannelData(1);
        for(let i=0;i<buffer.length;i++){
          const t=i/48000;
          left[i]=0.2*Math.sin(2*Math.PI*528*t);
          right[i]=0.1*Math.sin(2*Math.PI*800*t);
        }
        const copy=new Float32Array(10);buffer.copyFromChannel(copy,0,120);
        const copiedBack=ctx.createBuffer(1,19200,48000);
        copiedBack.copyToChannel(copy,0,120);
        if(Math.abs(copiedBack.getChannelData(0)[120]-left[120])>1e-7)throw new Error('AudioBuffer copy methods drifted');
        const player=ctx.createBufferSource();player.buffer=buffer;player.playbackRate.value=1.25;
        player.connect(ctx.destination);player.start(0);

        const delayed=ctx.createOscillator(),delayGain=ctx.createGain(),delay=ctx.createDelay(0.5);
        delayed.type='sine';delayed.frequency.value=440;
        delayGain.gain.value=0.2;delay.delayTime.value=0.2;
        delayed.connect(delayGain).connect(delay).connect(ctx.destination);
        delayed.start(0.4);delayed.stop(0.7);

        function filtered(type,cutoff,frequency,start,stop){
          const oscillator=ctx.createOscillator(),gain=ctx.createGain(),filter=ctx.createBiquadFilter();
          oscillator.type='sine';oscillator.frequency.value=frequency;gain.gain.value=0.2;
          filter.type=type;filter.frequency.value=cutoff;filter.Q.value=Math.SQRT1_2;
          oscillator.connect(gain).connect(filter).connect(ctx.destination);oscillator.start(start);oscillator.stop(stop);
          return filter;
        }
        const lowpass=filtered('lowpass',1000,400,1.0,1.4);
        filtered('lowpass',1000,4000,1.4,1.8);
        const highpass=filtered('highpass',1000,400,1.8,2.1);
        filtered('highpass',1000,4000,2.1,2.5);
        if(lowpass.type!=='lowpass'||highpass.type!=='highpass')throw new Error('Biquad type getter drifted');
        const box=document.getElementById('box');
        globalThis.__rw_set_time=seconds=>{box.style.left=Math.round(20+seconds*40)+'px';};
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
            "26",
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
        "buffer_left_660hz": amplitude(left, 0.05, 0.25, 660),
        "buffer_left_source_528hz": amplitude(left, 0.05, 0.25, 528),
        "buffer_right_1000hz": amplitude(right, 0.05, 0.25, 1000),
        "buffer_right_source_800hz": amplitude(right, 0.05, 0.25, 800),
        "delay_before_arrival_rms": rms(mono, 0.45, 0.58),
        "delay_arrived_440hz": amplitude(mono, 0.64, 0.84, 440),
        "lowpass_pass_400hz": amplitude(mono, 1.05, 1.35, 400),
        "lowpass_block_4000hz": amplitude(mono, 1.45, 1.75, 4000),
        "highpass_block_400hz": amplitude(mono, 1.83, 2.07, 400),
        "highpass_pass_4000hz": amplitude(mono, 2.15, 2.45, 4000),
    }
    checks = {
        "video_stream": (
            streams["video"]["nb_frames"] == "26"
            and streams["video"]["duration"] == "2.600000"
        ),
        "audio_stream": (
            streams["audio"]["codec_name"] == "aac"
            and streams["audio"]["sample_rate"] == "48000"
            and streams["audio"]["channels"] == 2
        ),
        "sample_count": stereo.shape[0] == round(2.6 * RATE),
        "buffer_left_rate_resampled": abs(metrics["buffer_left_660hz"] - 0.2) < 0.025,
        "buffer_left_old_frequency_absent": metrics["buffer_left_source_528hz"] < 0.02,
        "buffer_right_rate_resampled": abs(metrics["buffer_right_1000hz"] - 0.1) < 0.02,
        "buffer_channels_independent": metrics["buffer_right_source_800hz"] < 0.02,
        "delay_not_early": metrics["delay_before_arrival_rms"] < 0.003,
        "delay_arrived_with_gain": abs(metrics["delay_arrived_440hz"] - 0.2) < 0.025,
        "lowpass_passes_cutoff_below": metrics["lowpass_pass_400hz"] > 0.16,
        "lowpass_blocks_four_times_cutoff": metrics["lowpass_block_4000hz"] < 0.025,
        "highpass_attenuates_cutoff_below": metrics["highpass_block_400hz"] < 0.04,
        "highpass_passes_four_times_cutoff": metrics["highpass_pass_4000hz"] > 0.16,
    }
    if not all(checks.values()):
        raise RuntimeError(
            f"Web Audio buffer/effect checks failed: {json.dumps(checks)}; metrics={json.dumps(metrics)}"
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
        raise RuntimeError("two-worker buffer/effects output differs")

    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.webaudio-buffers-effects-probe.v1",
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
        "boundary": "Stereo AudioBufferSource with linear fractional-rate interpolation and upload at start; non-feedback DelayNode with automated fractional delay; lowpass/highpass BiquadFilterNode with AudioParam cutoff/Q/detune. Feedback cycles, AudioWorklet, panning, convolution and higher-order channel layouts are not claimed.",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

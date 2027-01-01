#!/usr/bin/env python3
"""Verify FFT ConvolverNode impulse responses and tails in rendered MP4/AAC."""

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
        "--output-dir", default="target/evidence/webaudio-convolver"
    )
    parser.add_argument(
        "--result", default="docs/results/webaudio-convolver.json"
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
        html,body{margin:0;width:100%;height:100%;background:#0d1721;overflow:hidden}
        #box{position:absolute;top:30px;left:20px;width:40px;height:24px;background:#8bd3dd}
        </style></head><body><div id="box"></div><script>
        const context=new AudioContext();
        function tone(buffer,channel,frequency,amplitude){
          const data=buffer.getChannelData(channel);
          for(let i=0;i<data.length;i++)data[i]=amplitude*Math.sin(2*Math.PI*frequency*i/buffer.sampleRate);
        }
        const mono=context.createBuffer(1,2400,48000);tone(mono,0,440,0.8);
        const monoImpulse=context.createBuffer(1,12000,48000);
        monoImpulse.getChannelData(0)[3840]=0.4;monoImpulse.getChannelData(0)[11520]=0.2;
        const monoSource=context.createBufferSource(),convolver=context.createConvolver();
        if(!(convolver instanceof ConvolverNode)||convolver.buffer!==null||!convolver.normalize||convolver.channelCountMode!=='clamped-max')throw new Error('Convolver defaults drifted');
        convolver.normalize=false;convolver.buffer=monoImpulse;
        monoSource.buffer=mono;monoSource.connect(convolver);convolver.connect(context.destination);monoSource.start(0.1);monoSource.stop(0.15);

        const stereo=context.createBuffer(2,2400,48000);tone(stereo,0,660,0.4);tone(stereo,1,1320,0.2);
        const stereoImpulse=context.createBuffer(2,5761,48000);
        stereoImpulse.getChannelData(0)[2400]=0.5;stereoImpulse.getChannelData(1)[5760]=1.0;
        const stereoSource=context.createBufferSource(),stereoConvolver=context.createConvolver();
        stereoConvolver.normalize=false;stereoConvolver.buffer=stereoImpulse;
        stereoSource.buffer=stereo;stereoSource.connect(stereoConvolver);stereoConvolver.connect(context.destination);stereoSource.start(0.8);stereoSource.stop(0.85);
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
            "14",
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
    ).reshape(-1,2)
    left = stereo[:,0]
    right = stereo[:,1]
    mono = stereo.mean(axis=1)
    metrics = {
        "mono_before_first_tap_440hz": amplitude(mono,0.12,0.17,440),
        "mono_first_tap_440hz": amplitude(mono,0.185,0.225,440),
        "mono_second_tap_440hz": amplitude(mono,0.345,0.385,440),
        "stereo_left_660hz": amplitude(left,0.855,0.895,660),
        "stereo_left_1320hz_residual": amplitude(left,0.855,0.895,1320),
        "stereo_right_1320hz": amplitude(right,0.925,0.965,1320),
        "stereo_right_660hz_residual": amplitude(right,0.925,0.965,660),
    }
    checks = {
        "video_stream": streams["video"]["nb_frames"]=="14" and streams["video"]["duration"]=="1.400000",
        "audio_stream": streams["audio"]["codec_name"]=="aac" and streams["audio"]["sample_rate"]=="48000" and streams["audio"]["channels"]==2,
        "sample_count": stereo.shape[0]==round(1.4*RATE),
        "no_early_impulse": metrics["mono_before_first_tap_440hz"]<0.025,
        "first_tap_amplitude": abs(metrics["mono_first_tap_440hz"]-0.32)<0.03,
        "second_tap_amplitude": abs(metrics["mono_second_tap_440hz"]-0.16)<0.025,
        "stereo_left_tap": abs(metrics["stereo_left_660hz"]-0.2)<0.025 and metrics["stereo_left_1320hz_residual"]<0.025,
        "stereo_right_tap": abs(metrics["stereo_right_1320hz"]-0.2)<0.025 and metrics["stereo_right_660hz_residual"]<0.025,
    }
    if not all(checks.values()):
        raise RuntimeError(f"Web Audio Convolver checks failed: {json.dumps(checks)}; metrics={json.dumps(metrics)}")

    parallel_video=output_dir/"output-workers2.mp4"
    parallel_args=list(encoded.args)
    parallel_args[parallel_args.index(str(video))]=str(parallel_video)
    ffmpeg_index=parallel_args.index("--ffmpeg")
    parallel_args[ffmpeg_index:ffmpeg_index]=["--workers","2"]
    parallel=subprocess.run(parallel_args,check=True,capture_output=True,text=True,timeout=60)
    serial_hash=hashlib.sha256(video.read_bytes()).hexdigest()
    parallel_hash=hashlib.sha256(parallel_video.read_bytes()).hexdigest()
    checks["multi_worker_byte_identical"]=serial_hash==parallel_hash
    if not checks["multi_worker_byte_identical"]:
        raise RuntimeError("two-worker Convolver output differs")

    report={
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ",time.gmtime()),
        "schema":"renderweave.webaudio-convolver-probe.v1",
        "cli":arguments.cli,"video":streams["video"],"audio":streams["audio"],
        "format":metadata["format"],"decoded_sample_frames":int(stereo.shape[0]),
        "metrics":metrics,"checks":checks,"receipt":receipt,
        "multi_worker":{"workers":2,"receipt":json.loads(parallel.stdout),"sha256":parallel_hash,"byte_identical_to_single_worker":serial_hash==parallel_hash},
        "external_wall_ms_including_process_start":wall_ms,
        "boundary":"Mono input/mono IR and stereo input/stereo IR with normalization disabled, synthesized 12,000-sample and 5,761-sample impulse responses, FFT partitioned convolution and tails after source stop. Four-channel true-stereo IR, normalization end-to-end AAC and browser-identical floating-point parity are not claimed.",
    }
    result_path=(root/arguments.result).resolve();result_path.parent.mkdir(parents=True,exist_ok=True)
    result_path.write_text(json.dumps(report,indent=2)+"\n",encoding="utf-8")
    print(json.dumps(report,indent=2))


if __name__ == "__main__":
    main()

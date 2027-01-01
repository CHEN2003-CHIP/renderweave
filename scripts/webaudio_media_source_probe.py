#!/usr/bin/env python3
"""Verify createMediaElementSource reroutes a real HTML audio file through Rust Web Audio."""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import time
import wave
from pathlib import Path

import numpy as np


RATE = 48_000


def write_tone(path: Path, frequency: float, duration: float, level: float) -> None:
    indices = np.arange(round(RATE * duration), dtype=np.float64)
    samples = np.sin(2 * np.pi * frequency * indices / RATE) * level
    pcm = np.clip(np.round(samples * 32767), -32768, 32767).astype("<i2")
    with wave.open(str(path), "wb") as output:
        output.setnchannels(1)
        output.setsampwidth(2)
        output.setframerate(RATE)
        output.writeframes(pcm.tobytes())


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
    parser.add_argument("--output-dir", default="target/evidence/webaudio-media-source")
    parser.add_argument("--result", default="docs/results/webaudio-media-source.json")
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

    write_tone(output_dir / "voice.wav", 440, 1.7, 0.4)
    page = output_dir / "page.html"
    page.write_text(
        """<!doctype html><html><head><style>
        html,body{margin:0;width:100%;height:100%;background:#08121c;overflow:hidden}
        #box{position:absolute;top:30px;left:20px;width:40px;height:24px;background:#58d9ff}
        </style></head><body><div id="box"></div>
        <audio id="voice" src="voice.wav" data-start="0.1" data-duration="1.4" data-volume="0.5"></audio>
        <script>
        const context=new AudioContext();
        const element=document.getElementById('voice');
        const source=context.createMediaElementSource(element);
        const gain=context.createGain(),delay=context.createDelay(0.5);
        gain.gain.setValueAtTime(0.5,0);
        gain.gain.setValueAtTime(1.0,0.8);
        delay.delayTime.value=0.1;
        source.connect(gain).connect(delay).connect(context.destination);
        if(source.mediaElement!==element||element.getAttribute('data-rw-webaudio-node')!=='1')throw new Error('media source did not bind its element');
        let reused=false;try{context.createMediaElementSource(element);}catch(error){reused=true;}
        if(!reused)throw new Error('media element source was reused');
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
            "17",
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
    metrics = {
        "before_element_start_rms": rms(mono, 0.0, 0.08),
        "before_graph_delay_rms": rms(mono, 0.12, 0.18),
        "gain_half_440hz": amplitude(mono, 0.25, 0.60, 440),
        "gain_one_after_delay_440hz": amplitude(mono, 1.00, 1.30, 440),
        "after_element_end_rms": rms(mono, 1.64, 1.70),
    }
    checks = {
        "video_stream": (
            streams["video"]["nb_frames"] == "17"
            and streams["video"]["duration"] == "1.700000"
        ),
        "audio_stream": (
            streams["audio"]["codec_name"] == "aac"
            and streams["audio"]["sample_rate"] == "48000"
            and streams["audio"]["channels"] == 2
        ),
        "sample_count": stereo.shape[0] == round(1.7 * RATE),
        "silent_before_element_start": metrics["before_element_start_rms"] < 0.002,
        "delay_blocks_direct_path": metrics["before_graph_delay_rms"] < 0.003,
        "gain_half_through_graph": abs(metrics["gain_half_440hz"] - 0.070711) < 0.012,
        "gain_one_after_delay": abs(metrics["gain_one_after_delay_440hz"] - 0.141421) < 0.018,
        "silent_after_visible_end": metrics["after_element_end_rms"] < 0.003,
    }
    if not all(checks.values()):
        raise RuntimeError(
            f"media element source checks failed: {json.dumps(checks)}; metrics={json.dumps(metrics)}"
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
        raise RuntimeError("two-worker media source output differs")

    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.webaudio-media-source-probe.v1",
        "cli": arguments.cli,
        "video": streams["video"],
        "audio": streams["audio"],
        "format": metadata["format"],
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
        "routing_contract": {
            "html_source_amplitude": 0.4,
            "html_data_volume": 0.5,
            "graph_gain_before_0_8s": 0.5,
            "graph_gain_after_0_8s": 1.0,
            "delay_seconds": 0.1,
            "expected_without_rerouting_full_power_amplitude": 0.3,
            "expected_with_rerouting_per_channel_amplitude": 0.070711,
            "expected_with_rerouting_full_power_amplitude": 0.1,
        },
        "boundary": "Verified HTMLAudioElement with a local WAV through MediaElementSource, Gain automation and Delay. Visual HTMLVideoElement sources, network streams, playback events/buffering, multiple contexts and dynamic graph connection history are not claimed.",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

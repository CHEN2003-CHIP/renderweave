#!/usr/bin/env python3
"""Render a scripted Web Audio graph into MP4 and verify its decoded spectrum."""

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
FREQUENCIES = (220, 330, 440, 550, 660, 1320, 1650)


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
    parser.add_argument("--output-dir", default="target/evidence/webaudio-graph")
    parser.add_argument("--result", default="docs/results/webaudio-graph.json")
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
        if(ctx.sampleRate!==48000||ctx.currentTime!==0)throw new Error('AudioContext clock drifted');

        const sine=ctx.createOscillator(), sineGain=ctx.createGain();
        sine.type='sine';sine.frequency.value=440;
        sineGain.gain.setValueAtTime(0.1,0);
        sineGain.gain.setValueAtTime(0.1,0.25);
        sineGain.gain.linearRampToValueAtTime(0.3,0.45);
        sineGain.gain.setValueAtTime(0.3,0.45);
        sine.connect(sineGain).connect(ctx.destination);sine.start(0);sine.stop(0.65);
        if(Math.abs(sine.frequency.value-440)>1e-6||Math.abs(sineGain.gain.value-0.1)>1e-6)throw new Error('AudioParam getter drifted');
        let cycleRejected=false;try{sineGain.connect(sine);}catch(error){cycleRejected=true;}
        if(!cycleRejected)throw new Error('audio graph cycle was accepted');

        const chirp=ctx.createOscillator(), chirpGain=ctx.createGain();
        chirp.type='sine';
        chirp.frequency.setValueAtTime(660,0.7);
        chirp.frequency.exponentialRampToValueAtTime(1320,0.9);
        chirpGain.gain.value=0.2;
        chirpGain.gain.setTargetAtTime(0.05,1.02,0.05);
        chirp.connect(chirpGain).connect(ctx.destination);chirp.start(0.7);chirp.stop(1.3);

        const square=ctx.createOscillator(), squareGain=ctx.createGain();
        square.type='square';square.frequency.value=220;squareGain.gain.value=0.1;
        square.connect(squareGain).connect(ctx.destination);square.start(1.3);square.stop(1.5);

        const saw=ctx.createOscillator(), sawGain=ctx.createGain();
        saw.type='sawtooth';saw.frequency.value=330;sawGain.gain.value=0.1;
        saw.connect(sawGain).connect(ctx.destination);saw.start(1.5);saw.stop(1.7);

        const triangle=ctx.createOscillator(), triangleGain=ctx.createGain();
        triangle.type='triangle';triangle.frequency.value=550;triangleGain.gain.value=0.1;
        triangle.connect(triangleGain).connect(ctx.destination);triangle.start(1.7);triangle.stop(1.9);

        const box=document.getElementById('box');
        let dc=null;
        globalThis.__rw_set_time=seconds=>{
          box.style.left=Math.round(20+seconds*50)+'px';
          if(seconds>=1.9&&!dc){
            dc=ctx.createConstantSource();dc.offset.value=0.1;
            dc.connect(ctx.destination);dc.start();dc.stop(2.1);
          }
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
            "21",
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
    samples = np.frombuffer(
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
    )
    samples = samples.reshape(-1, 2).mean(axis=1)
    windows = {
        "sine_initial_gain": (0.05, 0.20),
        "sine_linear_ramp_complete": (0.45, 0.65),
        "chirp_exponential_endpoint": (0.90, 1.00),
        "gain_target_decayed": (1.18, 1.28),
        "square": (1.30, 1.50),
        "sawtooth": (1.50, 1.70),
        "triangle": (1.70, 1.90),
        "constant_source_dc": (1.95, 2.05),
    }
    tones = {
        name: {
            str(frequency): amplitude(samples, start, end, frequency)
            for frequency in FREQUENCIES
        }
        for name, (start, end) in windows.items()
    }
    window_rms = {
        name: rms(samples, start, end) for name, (start, end) in windows.items()
    }
    temporary_leftovers = sorted(
        path.name for path in output_dir.iterdir() if path.name.startswith(".rw-")
    )
    checks = {
        "video_stream": (
            streams["video"]["nb_frames"] == "21"
            and streams["video"]["duration"] == "2.100000"
        ),
        "audio_stream": (
            streams["audio"]["codec_name"] == "aac"
            and streams["audio"]["sample_rate"] == "48000"
            and streams["audio"]["channels"] == 2
        ),
        "sample_count": samples.size == round(2.1 * RATE),
        "sine_initial_gain": abs(tones["sine_initial_gain"]["440"] - 0.1) < 0.01,
        "sine_linear_ramp": abs(tones["sine_linear_ramp_complete"]["440"] - 0.3) < 0.015,
        "exponential_frequency_endpoint": (
            abs(tones["chirp_exponential_endpoint"]["1320"] - 0.2) < 0.015
        ),
        "gain_target": (
            abs(tones["gain_target_decayed"]["1320"] - 0.05) < 0.015
        ),
        "square_fundamental": abs(tones["square"]["220"] - 0.127324) < 0.015,
        "square_third_harmonic": abs(tones["square"]["660"] - 0.042441) < 0.012,
        "sawtooth_fundamental": abs(tones["sawtooth"]["330"] - 0.063662) < 0.012,
        "sawtooth_second_harmonic": (
            abs(tones["sawtooth"]["660"] - 0.031831) < 0.012
        ),
        "triangle_fundamental": abs(tones["triangle"]["550"] - 0.081057) < 0.012,
        "triangle_third_harmonic": (
            abs(tones["triangle"]["1650"] - 0.009006) < 0.009
        ),
        "constant_source_dc": abs(window_rms["constant_source_dc"] - 0.1) < 0.01,
        "temporary_files_cleaned": not temporary_leftovers,
    }
    if not all(checks.values()):
        raise RuntimeError(
            f"Web Audio graph checks failed: {json.dumps(checks)}; tones={json.dumps(tones)}; rms={json.dumps(window_rms)}"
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
        raise RuntimeError("two-worker Web Audio output differs")

    html_tone = output_dir / "html-bed.wav"
    write_tone(html_tone, 990, 2.1, 0.2)
    mixed_page = output_dir / "mixed.html"
    mixed_page.write_text(
        page.read_text(encoding="utf-8").replace(
            "<script>",
            '<audio src="html-bed.wav" data-volume="0.5" data-duration="2.1"></audio><script>',
            1,
        ),
        encoding="utf-8",
    )
    mixed_video = output_dir / "mixed.mp4"
    mixed_args = list(encoded.args)
    mixed_args[mixed_args.index(str(page))] = str(mixed_page)
    mixed_args[mixed_args.index(str(video))] = str(mixed_video)
    mixed = subprocess.run(
        mixed_args, check=True, capture_output=True, text=True, timeout=60
    )
    mixed_samples = np.frombuffer(
        subprocess.check_output(
            [
                str(ffmpeg),
                "-v",
                "error",
                "-i",
                str(mixed_video),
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
    ).reshape(-1, 2).mean(axis=1)
    mixed_initial = {
        str(frequency): amplitude(mixed_samples, 0.05, 0.20, frequency)
        for frequency in (440, 990)
    }
    mixed_square = {
        str(frequency): amplitude(mixed_samples, 1.30, 1.50, frequency)
        for frequency in (220, 990)
    }
    checks["html_audio_and_graph_mix"] = (
        abs(mixed_initial["440"] - 0.1) < 0.015
        and abs(mixed_initial["990"] - 0.070711) < 0.012
        and abs(mixed_square["220"] - 0.127324) < 0.018
        and abs(mixed_square["990"] - 0.070711) < 0.012
    )
    if not checks["html_audio_and_graph_mix"]:
        raise RuntimeError("Web Audio and HTML audio did not coexist in the mix")

    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.webaudio-graph-probe.v1",
        "cli": arguments.cli,
        "video": streams["video"],
        "audio": streams["audio"],
        "format": metadata["format"],
        "decoded_samples": int(samples.size),
        "decoded_duration_s": samples.size / RATE,
        "spectral_windows": tones,
        "rms_windows": window_rms,
        "temporary_files_remaining": temporary_leftovers,
        "checks": checks,
        "receipt": receipt,
        "multi_worker": {
            "workers": 2,
            "receipt": json.loads(parallel.stdout),
            "sha256": parallel_hash,
            "byte_identical_to_single_worker": serial_hash == parallel_hash,
        },
        "html_audio_mix": {
            "receipt": json.loads(mixed.stdout),
            "initial_440hz": mixed_initial["440"],
            "html_bed_990hz_initial": mixed_initial["990"],
            "square_220hz_with_bed": mixed_square["220"],
            "html_bed_990hz_with_square": mixed_square["990"],
        },
        "external_wall_ms_including_process_start": wall_ms,
        "graph_contract": {
            "sources": ["sine", "square", "sawtooth", "triangle", "ConstantSource"],
            "nodes": ["OscillatorNode", "GainNode", "ConstantSourceNode", "AudioDestinationNode"],
            "automation": ["setValueAtTime", "linearRampToValueAtTime", "exponentialRampToValueAtTime", "setTargetAtTime"],
            "constant_source_created_from___rw_set_time": 1.9,
            "input_audio_files": 0,
        },
        "boundary": "Offline deterministic sine/square/sawtooth/triangle oscillators, ConstantSource, Gain, destination, AudioParam schedules, start/stop and static graph topology. AudioBufferSource, biquad/convolution/delay nodes, channel splitters, media element sources, Worklets and dynamic topology history are not claimed.",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

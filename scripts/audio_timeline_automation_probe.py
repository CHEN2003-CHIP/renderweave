#!/usr/bin/env python3
"""Verify frame-sampled runtime audio gain, mute, seek, source swap and connection."""

from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import subprocess
import time
import wave
from pathlib import Path

import numpy as np


RATE = 48_000
FREQUENCIES = (330, 440, 550, 660, 880, 990, 1320)


def write_segments(path: Path, segments: list[tuple[float, float, float]]) -> None:
    chunks = []
    for frequency, duration, amplitude in segments:
        time_axis = np.arange(round(RATE * duration), dtype=np.float64) / RATE
        chunks.append(np.sin(2 * np.pi * frequency * time_axis) * amplitude)
    samples = np.concatenate(chunks)
    pcm = np.clip(np.round(samples * 32767), -32768, 32767).astype("<i2")
    with wave.open(str(path), "wb") as output:
        output.setnchannels(1)
        output.setsampwidth(2)
        output.setframerate(RATE)
        output.writeframes(pcm.tobytes())


def window_metrics(samples: np.ndarray, start: float, end: float) -> dict[str, float]:
    segment = samples[round(start * RATE) : round(end * RATE)]
    indices = np.arange(segment.size)
    result: dict[str, float] = {
        "rms": float(np.sqrt(np.mean(segment**2))),
    }
    for frequency in FREQUENCIES:
        amplitude = (
            abs(
                np.sum(
                    segment * np.exp(-2j * np.pi * frequency * indices / RATE)
                )
            )
            * 2
            / segment.size
        )
        result[f"amplitude_{frequency}hz"] = float(amplitude)
    return result


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument(
        "--output-dir", default="target/evidence/audio-timeline-automation"
    )
    parser.add_argument(
        "--result", default="docs/results/audio-timeline-automation.json"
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

    # Each successive source position has a distinct frequency, making frame-sampled
    # playback position observable in the final AAC spectrum.
    write_segments(
        output_dir / "voice.wav",
        [(440, 0.3, 0.4), (550, 0.3, 0.4), (660, 0.3, 0.4), (770, 0.3, 0.4)],
    )
    write_segments(
        output_dir / "seek.wav",
        [(330, 0.2, 0.4), (550, 0.2, 0.4), (880, 0.2, 0.4), (990, 0.2, 0.4)],
    )
    write_segments(output_dir / "swap-a.wav", [(660, 0.2, 0.4)])
    write_segments(output_dir / "swap-b.wav", [(1320, 0.2, 0.4)])

    page = output_dir / "page.html"
    page.write_text(
        """<!doctype html><html><head><style>
        html,body{margin:0;width:100%;height:100%;background:#08121c;overflow:hidden}
        #box{position:absolute;top:30px;left:20px;width:40px;height:24px;background:#58d9ff}
        </style></head><body><div id="box"></div><script>
        let voice=null, second=null, looped=null;
        let changedGain=false, mutedVoice=false, resumedVoice=false;
        let removedVoice=false, createdSecond=false, soughtSecond=false, removedSecond=false;
        let createdLoop=false, swappedLoop=false, removedLoop=false;
        const box=document.getElementById('box');
        globalThis.__rw_set_time=seconds=>{
          box.style.left=Math.round(20+seconds*80)+'px';
          if(!voice&&!removedVoice){
            voice=new Audio('voice.wav');
            voice.volume=0.5;
            voice.setAttribute('data-start','0');
            document.body.appendChild(voice);
          }
          if(seconds>=0.3&&!changedGain){voice.volume=1;changedGain=true;}
          if(seconds>=0.6&&!mutedVoice){voice.muted=true;mutedVoice=true;}
          if(seconds>=0.8&&!resumedVoice){voice.muted=false;resumedVoice=true;}
          if(seconds>=0.9&&!removedVoice){
            document.body.removeChild(voice);removedVoice=true;
          }
          if(seconds>=0.9&&!createdSecond){
            second=new Audio('seek.wav');second.volume=0.4;document.body.appendChild(second);createdSecond=true;
          }
          if(seconds>=1.1&&!soughtSecond){second.currentTime=0.4;soughtSecond=true;}
          if(seconds>=1.5&&!removedSecond){
            document.body.removeChild(second);removedSecond=true;
          }
          if(seconds>=1.5&&!createdLoop){
            looped=new Audio('swap-a.wav');looped.volume=0.25;looped.loop=true;
            document.body.appendChild(looped);createdLoop=true;
          }
          if(seconds>=1.8&&!swappedLoop){looped.src='swap-b.wav';swappedLoop=true;}
          if(seconds>=2.1&&!removedLoop){
            document.body.removeChild(looped);removedLoop=true;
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
    samples = np.frombuffer(
        subprocess.check_output(
            [
                str(ffmpeg),
                "-v",
                "error",
                "-i",
                str(video),
                "-vn",
                "-ac",
                "1",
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
    expectations = {
        "initial_gain_half": (0.05, 0.25, 440, 0.20),
        "gain_changed_to_one": (0.35, 0.55, 550, 0.40),
        "muted_at_source_position_600ms": (0.62, 0.72, None, None),
        "resumed_at_source_position_800ms": (0.80, 0.90, 660, 0.40),
        "created_second_source": (0.92, 1.02, 330, 0.16),
        "seek_restarted_at_400ms": (1.12, 1.22, 880, 0.16),
        "seek_continued_to_600ms": (1.34, 1.44, 990, 0.16),
        "created_loop_first_pass": (1.52, 1.62, 660, 0.10),
        "loop_second_pass_at_1700ms": (1.70, 1.80, 660, 0.10),
        "source_swap_reset_to_swap_b": (1.82, 1.92, 1320, 0.10),
        "new_source_loop_at_2000ms": (2.00, 2.10, 1320, 0.10),
        "after_final_removal": (2.12, 2.25, None, None),
    }
    windows = {
        name: window_metrics(samples, start, end)
        for name, (start, end, _, _) in expectations.items()
    }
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
        "sample_count": samples.size == round(2.3 * RATE),
    }
    window_checks = {}
    for name, (_, _, frequency, amplitude) in expectations.items():
        measured = windows[name]
        if frequency is None:
            passed = measured["rms"] < 0.002
            detail = {"rms": measured["rms"]}
        else:
            target = measured[f"amplitude_{frequency}hz"]
            other = max(
                measured[f"amplitude_{candidate}hz"]
                for candidate in FREQUENCIES
                if candidate != frequency
            )
            passed = abs(target - amplitude) < 0.015 and other < 0.015
            detail = {
                "target_hz": frequency,
                "target_amplitude": target,
                "expected_amplitude": amplitude,
                "largest_other_frequency_amplitude": other,
            }
        window_checks[name] = {"passed": passed, **detail}
        checks[name] = passed
    if not all(checks.values()):
        raise RuntimeError(
            f"audio automation checks failed: {json.dumps(checks)}; windows={json.dumps(windows)}"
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
        raise RuntimeError("two-worker audio automation output differs")

    cache_directory = output_dir / "artifact-cache"
    shutil.rmtree(cache_directory, ignore_errors=True)
    cached_video = output_dir / "output-cached.mp4"
    cache_args = list(encoded.args)
    cache_args[cache_args.index(str(video))] = str(cached_video)
    ffmpeg_index = cache_args.index("--ffmpeg")
    cache_args[ffmpeg_index:ffmpeg_index] = ["--cache-dir", str(cache_directory)]
    cold_started = time.perf_counter()
    cold = subprocess.run(
        cache_args, check=True, capture_output=True, text=True, timeout=60
    )
    cold_wall_ms = (time.perf_counter() - cold_started) * 1000
    warm_started = time.perf_counter()
    warm = subprocess.run(
        cache_args, check=True, capture_output=True, text=True, timeout=60
    )
    warm_wall_ms = (time.perf_counter() - warm_started) * 1000
    cold_receipt = json.loads(cold.stdout)
    warm_receipt = json.loads(warm.stdout)
    cache_hash = hashlib.sha256(cached_video.read_bytes()).hexdigest()
    checks["warm_artifact_hit"] = bool(warm_receipt["artifact_cache_hit"])
    checks["warm_artifact_byte_identical"] = cache_hash == serial_hash
    swap_b_bytes = (output_dir / "swap-b.wav").read_bytes()
    write_segments(output_dir / "swap-b.wav", [(1760, 0.2, 0.4)])
    invalidated = subprocess.run(
        cache_args, check=True, capture_output=True, text=True, timeout=60
    )
    invalidated_receipt = json.loads(invalidated.stdout)
    invalidated_hash = hashlib.sha256(cached_video.read_bytes()).hexdigest()
    (output_dir / "swap-b.wav").write_bytes(swap_b_bytes)
    checks["audio_content_change_invalidates_alias"] = (
        not invalidated_receipt["artifact_cache_hit"] and invalidated_hash != serial_hash
    )
    if not all(checks.values()):
        raise RuntimeError(f"artifact-cache checks failed: {json.dumps(checks)}")

    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.audio-timeline-automation-probe.v1",
        "cli": arguments.cli,
        "video": streams["video"],
        "audio": streams["audio"],
        "format": metadata["format"],
        "decoded_samples": int(samples.size),
        "decoded_duration_s": samples.size / RATE,
        "spectral_windows": windows,
        "window_checks": window_checks,
        "checks": checks,
        "receipt": receipt,
        "multi_worker": {
            "workers": 2,
            "receipt": json.loads(parallel.stdout),
            "sha256": parallel_hash,
            "byte_identical_to_single_worker": serial_hash == parallel_hash,
        },
        "artifact_cache": {
            "cold": cold_receipt,
            "warm": warm_receipt,
            "cold_external_wall_ms_including_process_start": cold_wall_ms,
            "warm_external_wall_ms_including_process_start": warm_wall_ms,
            "sha256": cache_hash,
            "byte_identical_to_uncached": cache_hash == serial_hash,
            "changed_swap_b": {
                "receipt": invalidated_receipt,
                "sha256": invalidated_hash,
                "rejected_warm_alias": not invalidated_receipt["artifact_cache_hit"],
                "output_changed": invalidated_hash != serial_hash,
            },
        },
        "external_wall_ms_including_process_start": wall_ms,
        "timeline_contract": {
            "sampling": "23 frames at 10 fps, state read immediately after each __rw_set_time call",
            "initial_audio_nodes": 0,
            "dynamic_create": {"voice": 0.0, "seek": 0.9, "looped": 1.5},
            "gain_600_to_one": 0.3,
            "mute_resume": [0.6, 0.8],
            "runtime_seek": {"at": 1.1, "source_seconds": 0.4},
            "source_swap": {"at": 1.8, "from": "swap-a.wav", "to": "swap-b.wav"},
            "removals": {"voice": 0.9, "seek": 1.5, "looped": 2.1},
        },
        "boundary": "Frame-sampled __rw_set_time mutations are supported. Continuous between-frame automation, browser playback clock/events and Web Audio graphs are not claimed.",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

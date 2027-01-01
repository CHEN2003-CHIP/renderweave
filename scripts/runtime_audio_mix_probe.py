#!/usr/bin/env python3
"""Verify script-created HTML audio elements drive the offline AAC mix."""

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
FREQUENCIES = (220, 330, 440, 660, 880)


def write_segments(path: Path, segments: list[tuple[float, float, float]]) -> None:
    """Writes mono sine segments as (frequency, duration, amplitude)."""
    chunks = []
    for frequency, duration, amplitude in segments:
        time_axis = np.arange(round(RATE * duration), dtype=np.float64) / RATE
        chunks.append(np.sin(2 * np.pi * frequency * time_axis) * amplitude)
    samples = np.concatenate(chunks) if chunks else np.empty(0)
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
    parser.add_argument("--output-dir", default="target/evidence/runtime-audio-mix")
    parser.add_argument("--result", default="docs/results/runtime-audio-mix.json")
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

    # The first 150 ms are 440 Hz. Setting currentTime=0.15 must therefore remove
    # 440 Hz and start the mixed output on the later 660 Hz section.
    write_segments(
        output_dir / "voice.wav",
        [(440, 0.15, 0.4), (660, 0.65, 0.4)],
    )
    write_segments(output_dir / "bed.wav", [(880, 0.3, 0.24)])
    write_segments(output_dir / "muted.wav", [(220, 0.8, 0.4)])
    write_segments(output_dir / "removed.wav", [(330, 0.8, 0.4)])

    page = output_dir / "page.html"
    page.write_text(
        """<!doctype html><html><head><style>
        html,body{margin:0;width:100%;height:100%;background:#08121c;overflow:hidden}
        #box{position:absolute;top:30px;left:20px;width:40px;height:24px;background:#58d9ff}
        </style></head><body><div id="box"></div><script>
        const voice=document.createElement('audio');
        voice.src='missing-before-replacement.wav';
        voice.src='voice.wav';
        voice.volume=0.5;
        voice.currentTime=0.15;
        voice.setAttribute('data-start','0.2');
        document.body.appendChild(voice);

        const bed=new Audio('bed.wav');
        bed.volume=0.25;
        bed.loop=true;
        bed.setAttribute('data-start','0.6');
        bed.setAttribute('data-duration','0.45');
        document.body.appendChild(bed);

        const muted=document.createElement('audio');
        muted.src='muted.wav';
        muted.volume=0.8;
        muted.muted=true;
        document.body.appendChild(muted);

        const removed=new Audio('removed.wav');
        removed.volume=0.8;
        document.body.appendChild(removed);
        document.body.removeChild(removed);

        if(voice.volume!==0.5||voice.currentTime!==0.15||!bed.loop||!muted.muted)throw new Error('runtime audio properties drifted');
        const connected=document.querySelectorAll('audio');
        if(connected.length!==3||connected.some(item=>item.src==='removed.wav'))throw new Error('runtime audio connection state drifted');
        globalThis.__rw_runtime_audio_ready=true;
        const box=document.getElementById('box');
        globalThis.__rw_set_time=seconds=>{box.style.left=Math.round(20+seconds*80)+'px';};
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
            "12",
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
    windows = {
        "before_start": window_metrics(samples, 0.02, 0.15),
        "voice_after_runtime_seek": window_metrics(samples, 0.24, 0.34),
        "voice_and_looped_bed": window_metrics(samples, 0.65, 0.85),
        "bed_second_pass_only": window_metrics(samples, 0.90, 1.00),
        "after_end": window_metrics(samples, 1.08, 1.18),
    }
    forbidden = max(
        max(window["amplitude_220hz"], window["amplitude_330hz"])
        for window in windows.values()
    )
    amplitude_ratio = (
        windows["bed_second_pass_only"]["amplitude_880hz"]
        / windows["voice_after_runtime_seek"]["amplitude_660hz"]
    )
    checks = {
        "video_stream": (
            streams["video"]["nb_frames"] == "12"
            and streams["video"]["duration"] == "1.200000"
        ),
        "audio_stream": (
            streams["audio"]["codec_name"] == "aac"
            and streams["audio"]["sample_rate"] == "48000"
            and streams["audio"]["channels"] == 2
        ),
        "silent_before_and_after": (
            windows["before_start"]["rms"] < 0.002
            and windows["after_end"]["rms"] < 0.002
        ),
        "voice_seek_removed_440hz": (
            windows["voice_after_runtime_seek"]["amplitude_660hz"] > 0.16
            and windows["voice_after_runtime_seek"]["amplitude_440hz"] < 0.01
        ),
        "loop_persisted_on_second_pass": (
            windows["voice_and_looped_bed"]["amplitude_880hz"] > 0.04
            and windows["bed_second_pass_only"]["amplitude_660hz"] < 0.01
            and windows["bed_second_pass_only"]["amplitude_880hz"] > 0.04
        ),
        "volume_ratio": abs(amplitude_ratio - 0.3) < 0.035,
        "muted_and_removed_absent": forbidden < 0.01,
        "sample_count": samples.size == round(1.2 * RATE),
    }
    parallel_video = output_dir / "output-workers2.mp4"
    parallel_arguments = list(encoded.args)
    parallel_arguments[parallel_arguments.index(str(video))] = str(parallel_video)
    ffmpeg_index = parallel_arguments.index("--ffmpeg")
    parallel_arguments[ffmpeg_index:ffmpeg_index] = ["--workers", "2"]
    parallel_encoded = subprocess.run(
        parallel_arguments,
        check=True,
        capture_output=True,
        text=True,
        timeout=60,
    )
    serial_hash = hashlib.sha256(video.read_bytes()).hexdigest()
    parallel_hash = hashlib.sha256(parallel_video.read_bytes()).hexdigest()
    checks["multi_worker_byte_identical"] = serial_hash == parallel_hash
    cache_directory = output_dir / "artifact-cache"
    shutil.rmtree(cache_directory, ignore_errors=True)
    cached_video = output_dir / "output-cached.mp4"
    cache_arguments = list(encoded.args)
    cache_arguments[cache_arguments.index(str(video))] = str(cached_video)
    ffmpeg_index = cache_arguments.index("--ffmpeg")
    cache_arguments[ffmpeg_index:ffmpeg_index] = ["--cache-dir", str(cache_directory)]
    cold_started = time.perf_counter()
    cold_encoded = subprocess.run(
        cache_arguments, check=True, capture_output=True, text=True, timeout=60
    )
    cold_wall_ms = (time.perf_counter() - cold_started) * 1000
    warm_started = time.perf_counter()
    warm_encoded = subprocess.run(
        cache_arguments, check=True, capture_output=True, text=True, timeout=60
    )
    warm_wall_ms = (time.perf_counter() - warm_started) * 1000
    cold_receipt = json.loads(cold_encoded.stdout)
    warm_receipt = json.loads(warm_encoded.stdout)
    cache_hash = hashlib.sha256(cached_video.read_bytes()).hexdigest()
    checks["artifact_cache_alias_byte_identical"] = cache_hash == serial_hash
    checks["warm_cache_hit"] = bool(warm_receipt["artifact_cache_hit"])
    bed_bytes = (output_dir / "bed.wav").read_bytes()
    write_segments(output_dir / "bed.wav", [(990, 0.3, 0.24)])
    changed_encoded = subprocess.run(
        cache_arguments, check=True, capture_output=True, text=True, timeout=60
    )
    changed_receipt = json.loads(changed_encoded.stdout)
    changed_hash = hashlib.sha256(cached_video.read_bytes()).hexdigest()
    (output_dir / "bed.wav").write_bytes(bed_bytes)
    checks["audio_byte_change_invalidates_cache"] = (
        not changed_receipt["artifact_cache_hit"] and changed_hash != serial_hash
    )
    if not all(checks.values()):
        raise RuntimeError(
            f"runtime audio checks failed: {json.dumps(checks)}; windows={json.dumps(windows)}"
        )

    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.runtime-audio-mix-probe.v1",
        "cli": arguments.cli,
        "video": streams["video"],
        "audio": streams["audio"],
        "format": metadata["format"],
        "decoded_samples": int(samples.size),
        "decoded_duration_s": samples.size / RATE,
        "spectral_windows": windows,
        "forbidden_tone_max_amplitude": forbidden,
        "bed_to_voice_amplitude_ratio": amplitude_ratio,
        "checks": checks,
        "receipt": receipt,
        "multi_worker": {
            "workers": 2,
            "receipt": json.loads(parallel_encoded.stdout),
            "sha256": parallel_hash,
            "byte_identical_to_single_worker": serial_hash == parallel_hash,
        },
        "artifact_cache": {
            "cold": cold_receipt,
            "warm": warm_receipt,
            "warm_external_wall_ms_including_process_start": warm_wall_ms,
            "cold_external_wall_ms_including_process_start": cold_wall_ms,
            "sha256": cache_hash,
            "byte_identical_to_uncached": cache_hash == serial_hash,
            "bed_wav_change": {
                "receipt": changed_receipt,
                "sha256": changed_hash,
                "rejected_warm_alias": not changed_receipt["artifact_cache_hit"],
                "output_changed": changed_hash != serial_hash,
            },
        },
        "external_wall_ms_including_process_start": wall_ms,
        "provenance": {
            "created_with_document_create_element": "voice.wav",
            "created_with_new_audio": ["bed.wav", "removed.wav"],
            "src_replaced_before_append": "missing-before-replacement.wav -> voice.wav",
            "runtime_volume": {"voice": 0.5, "bed": 0.25},
            "runtime_current_time_seconds": 0.15,
            "runtime_loop": True,
            "runtime_muted_excluded": "muted.wav (220 Hz)",
            "detached_node_excluded": "removed.wav (330 Hz)",
            "requested_delay_seconds": {"voice": 0.2, "bed": 0.6},
            "bed_visible_duration_seconds": 0.45,
        },
        "boundary": "Initialization-time connected DOM is snapshotted before offline mixing. Runtime nodes and properties changed by __rw_set_time callbacks, automation curves, Web Audio graphs and cross-worker mutation logs are not claimed.",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

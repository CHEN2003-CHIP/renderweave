#!/usr/bin/env python3
"""Paired 1080p short-video benchmark for RenderWeave's persistent Chrome backend."""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import re
import statistics
import subprocess
import time

import numpy as np
import psutil


ROOT = Path(__file__).resolve().parents[1]
PROJECT = ROOT / "target/upstream-hyperframes-b458ab3/registry/examples/path-traced-3d"
HYPERFRAMES = ROOT / "target/tools/npm-cache/_npx/5755502c08473b0d/node_modules/hyperframes/bin/hyperframes.mjs"
RWEAWE = ROOT / "target/release/rweave.exe"
FFMPEG = "ffmpeg"
FFPROBE = "ffprobe"
ARTIFACTS = ROOT / "target/external-acceptance/chrome-backend-benchmark"
WIDTH = 1920
HEIGHT = 1080
FPS = 30
FRAMES = 3
ROUNDS = 3
UPSTREAM_COMMIT = "b458ab34d1acc6dd497383ac9dd2ccfca9172247"
UPSTREAM_BUNDLE_SHA256 = "a247cb7f88eff8b1d423a2892e5ca27c7d03d83939fe0ca6fa9a11c7f9f21fc9"


@dataclass
class Run:
    arm: str
    round_index: int
    wall_ms: float
    sampled_peak_rss_mib: float
    output: Path
    log: str
    receipt: dict[str, object] | None


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def command_output(command: list[str]) -> str:
    return subprocess.check_output(command, cwd=ROOT, text=True, errors="replace").strip()


def process_tree_rss_mib(root_pid: int) -> float:
    try:
        root = psutil.Process(root_pid)
        processes = [root, *root.children(recursive=True)]
    except (psutil.NoSuchProcess, psutil.AccessDenied):
        return 0.0
    total = 0
    for process in processes:
        try:
            total += process.memory_info().rss
        except (psutil.NoSuchProcess, psutil.AccessDenied):
            continue
    return total / (1024 * 1024)


def run_measured(
    arm: str,
    round_index: int,
    command: list[str],
    output: Path,
) -> Run:
    log_path = ARTIFACTS / f"{arm}-round-{round_index}.log"
    output.unlink(missing_ok=True)
    log_path.unlink(missing_ok=True)
    peak_rss = 0.0
    started = time.perf_counter()
    with log_path.open("w", encoding="utf-8") as log_file:
        process = subprocess.Popen(
            command,
            cwd=ROOT,
            stdout=log_file,
            stderr=subprocess.STDOUT,
            text=True,
        )
        while process.poll() is None:
            peak_rss = max(peak_rss, process_tree_rss_mib(process.pid))
            if time.perf_counter() - started > 180:
                process.kill()
                raise RuntimeError(f"{arm} round {round_index} exceeded 180 seconds")
            time.sleep(0.025)
        wall_ms = (time.perf_counter() - started) * 1000.0
        returncode = process.wait()
    text = log_path.read_text(encoding="utf-8", errors="replace")
    if returncode != 0:
        raise RuntimeError(f"{arm} round {round_index} failed ({returncode}):\n{text}")
    receipt = None
    if arm == "renderweave":
        receipt = json.loads(text)
    return Run(arm, round_index, wall_ms, peak_rss, output, text, receipt)


def decode_frames(path: Path, frame_count: int) -> np.ndarray:
    result = subprocess.run(
        [
            FFMPEG,
            "-v",
            "error",
            "-i",
            str(path),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ],
        cwd=ROOT,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=True,
    )
    expected = WIDTH * HEIGHT * 3 * frame_count
    if len(result.stdout) != expected:
        raise RuntimeError(f"decoded {len(result.stdout)} bytes from {path}, expected {expected}")
    return np.frombuffer(result.stdout, dtype=np.uint8).reshape(frame_count, HEIGHT, WIDTH, 3)


def compare_frames(left: np.ndarray, right: np.ndarray) -> dict[str, float | int]:
    difference = left.astype(np.float32) - right.astype(np.float32)
    mse = float(np.mean(difference * difference))
    psnr = None if mse == 0 else float(10.0 * np.log10((255.0 * 255.0) / mse))
    return {
        "psnr_db": psnr,
        "mean_absolute_rgb_difference": float(np.mean(np.abs(difference))),
        "max_channel_difference": int(np.max(np.abs(difference))),
        "different_pixels_percent": float(np.mean(np.any(left != right, axis=3)) * 100.0),
    }


def median(values: list[float]) -> float:
    return float(statistics.median(values))


def main() -> None:
    global FRAMES, ROUNDS
    parser = argparse.ArgumentParser()
    parser.add_argument("--frames", type=int, default=3)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--workers", type=int, default=1)
    parser.add_argument("--separate-browsers", action="store_true")
    parser.add_argument(
        "--capture-mode", choices=("auto", "begin-frame", "screenshot"), default="auto"
    )
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    if args.frames <= 0 or args.rounds <= 0 or args.workers <= 0:
        parser.error("--frames, --rounds and --workers must be positive")
    FRAMES = args.frames
    ROUNDS = args.rounds
    if FRAMES == 3 and args.workers == 1:
        default_name = "docs/results/hyperframes-chrome-backend-1080.json"
    elif args.workers == 1:
        default_name = f"docs/results/hyperframes-chrome-backend-1080-{FRAMES}f.json"
    else:
        if args.separate_browsers or args.capture_mode == "begin-frame":
            isolation = "separate"
        elif args.capture_mode == "screenshot":
            isolation = "shared"
        else:
            isolation = "auto"
        mode_suffix = "" if args.capture_mode == "auto" else f"-{args.capture_mode}"
        default_name = (
            f"docs/results/hyperframes-chrome-backend-1080-{FRAMES}f-{args.workers}w-{isolation}{mode_suffix}.json"
        )
    report_path = args.report or ROOT / default_name
    ARTIFACTS.mkdir(parents=True, exist_ok=True)
    bundle = PROJECT / "assets/vendor/three-path-tracer.min.js"
    if sha256(bundle) != UPSTREAM_BUNDLE_SHA256:
        raise RuntimeError("three-path-tracer bundle does not match the pinned upstream asset")
    if not RWEAWE.exists() or not HYPERFRAMES.exists():
        raise RuntimeError("build target/release/rweave.exe and install the pinned HyperFrames first")
    chrome_path = Path(command_output(["node", str(HYPERFRAMES), "browser", "path"]).splitlines()[-1])
    if not chrome_path.is_file():
        raise RuntimeError(f"HyperFrames did not provide a usable browser path: {chrome_path}")

    rweave_command = [
        str(RWEAWE),
        "render-web",
        "--backend",
        "chrome",
        "--chrome",
        str(chrome_path),
        "--input",
        str(PROJECT / "index.html"),
        "--width",
        str(WIDTH),
        "--height",
        str(HEIGHT),
        "--fps",
        str(FPS),
        "--frames",
        str(FRAMES),
        "--workers",
        str(args.workers),
        "--crf",
        "18",
        "--preset",
        "medium",
    ]
    hyperframes_command = [
        "node",
        str(HYPERFRAMES),
        "render",
        "--format",
        "mp4",
        "--start",
        "0",
        "--end",
        f"{FRAMES / FPS:.6f}".rstrip("0").rstrip("."),
        "--fps",
        str(FPS),
        "--workers",
        str(args.workers),
        "--no-wait",
        "--crf",
        "18",
    ]
    if args.separate_browsers:
        rweave_command.append("--chrome-separate-browsers")
    if args.capture_mode != "auto":
        rweave_command.extend(["--chrome-capture-mode", args.capture_mode])

    runs: list[Run] = []
    for round_index in range(ROUNDS):
        order = ["renderweave", "hyperframes"]
        if round_index % 2:
            order.reverse()
        for arm in order:
            output = ARTIFACTS / f"{arm}-round-{round_index}.mp4"
            if arm == "renderweave":
                command = [*rweave_command, "--output", str(output)]
            else:
                command = [*hyperframes_command, "--output", str(output), str(PROJECT)]
            run = run_measured(arm, round_index, command, output)
            runs.append(run)
            print(f"{arm} round {round_index}: wall={run.wall_ms:.1f} ms rss={run.sampled_peak_rss_mib:.1f} MiB", flush=True)

    quality: list[dict[str, float | int]] = []
    for round_index in range(ROUNDS):
        by_arm = {run.arm: run for run in runs if run.round_index == round_index}
        comparison = compare_frames(
            decode_frames(by_arm["renderweave"].output, FRAMES),
            decode_frames(by_arm["hyperframes"].output, FRAMES),
        )
        comparison["round"] = round_index
        quality.append(comparison)

    arms: dict[str, object] = {}
    for arm in ("renderweave", "hyperframes"):
        selected = [run for run in runs if run.arm == arm]
        wall = [run.wall_ms for run in selected]
        rss = [run.sampled_peak_rss_mib for run in selected]
        arm_report: dict[str, object] = {
            "wall_ms_runs": [round(value, 3) for value in wall],
            "wall_ms_median": round(median(wall), 3),
            "sampled_peak_process_tree_rss_mib_runs": [round(value, 3) for value in rss],
            "sampled_peak_process_tree_rss_mib_median": round(median(rss), 3),
            "output_bytes_runs": [run.output.stat().st_size for run in selected],
            "output_bytes_median": int(median([run.output.stat().st_size for run in selected])),
        }
        if arm == "renderweave":
            receipts = [run.receipt for run in selected]
            arm_report["internal_receipts"] = receipts
        else:
            internal = []
            for run in selected:
                match = re.search(r"rendered in ([0-9.]+)s", run.log)
                internal.append(float(match.group(1)) * 1000.0 if match else None)
            arm_report["internal_rendered_ms_runs"] = internal
        arms[arm] = arm_report

    first_receipt = arms["renderweave"]["internal_receipts"][0]
    actual_isolation = (
        "shared" if first_receipt.get("shared_browser_pool") else "separate"
    )

    rw_wall = float(arms["renderweave"]["wall_ms_median"])
    hf_wall = float(arms["hyperframes"]["wall_ms_median"])
    report = {
        "schema": "renderweave.hyperframes-chrome-backend-benchmark.v1",
        "created_unix_seconds": int(time.time()),
        "status": "experimental-short-task-gate",
        "scope": {
            "width": WIDTH,
            "height": HEIGHT,
            "fps": FPS,
            "frames": FRAMES,
            "workers": args.workers,
            "renderweave_browser_processes": actual_isolation,
            "renderweave_capture_mode": args.capture_mode,
            "rounds_per_arm": ROUNDS,
            "order": "alternating each round",
            "no_model_calls": True,
        },
        "inputs": {
            "upstream_commit": UPSTREAM_COMMIT,
            "project_entry_sha256": sha256(PROJECT / "index.html"),
            "three_path_tracer_bundle_sha256": sha256(bundle),
            "rweave_binary_sha256": sha256(RWEAWE),
        },
        "environment": {
            "platform": os.name,
            "python": command_output(["python", "--version"]),
            "node": command_output(["node", "--version"]),
            "ffmpeg": command_output([FFMPEG, "-version"]).splitlines()[0],
            "chrome_version": command_output([str(chrome_path), "--version"]),
            "browser_path": str(chrome_path),
            "browser_sha256": sha256(chrome_path),
            "browser_capture_profile": "HeadlessExperimental.beginFrame with ANGLE D3D11 hardware GPU",
        },
        "arms": arms,
        "external_wall_ratio_hyperframes_over_renderweave": round(hf_wall / rw_wall, 4),
        "external_wall_reduction_percent": round((1.0 - rw_wall / hf_wall) * 100.0, 3),
        "paired_decoded_frame_quality": quality,
        "limits": [
            (
                f"This is a {FRAMES}-frame cold-start inclusive task; it does not establish "
                "throughput for long videos or other GPU/media workloads."
            ),
            "Process-tree RSS is sampled every 25 ms and can miss short peaks or exited children.",
            "Both arms use CRF 18, but their encoder wrappers and H.264 presets are not proven identical.",
            "No model calls are made; command-line bytes are not reported as model-token savings.",
            (
                f"Both arms use {args.workers} independent browser worker(s); process-tree RSS "
                "includes all browser, renderer, GPU helper and encoder processes."
            ),
        ],
    }
    report_path.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Fault-inject cancellation, corrupt a checkpoint and verify verified resume."""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import time


ROOT = Path(__file__).resolve().parents[1]
PROJECT = ROOT / "target/upstream-hyperframes-b458ab3/registry/examples/path-traced-3d"
HYPERFRAMES = ROOT / "target/tools/npm-cache/_npx/5755502c08473b0d/node_modules/hyperframes/bin/hyperframes.mjs"
RWEAWE = ROOT / "target/release/rweave.exe"
ARTIFACTS = ROOT / "target/external-acceptance/chrome-run-control-probe"
FRAMES = 60
FPS = 30
CANCEL_AT = 12
WIDTH = 1920
HEIGHT = 1080


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def read_json(path: Path) -> dict[str, object] | None:
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (FileNotFoundError, json.JSONDecodeError, PermissionError):
        return None


def chrome_path() -> Path:
    output = subprocess.check_output(
        ["node", str(HYPERFRAMES), "browser", "path"],
        cwd=ROOT,
        text=True,
        errors="replace",
    ).strip()
    path = Path(output.splitlines()[-1])
    if not path.is_file():
        raise RuntimeError(f"HyperFrames did not provide a browser: {path}")
    return path


def command(
    chrome: Path,
    output: Path,
    cache: Path,
    progress: Path,
    cancel: Path,
    workers: int,
    separate_browsers: bool,
    capture_mode: str,
) -> list[str]:
    command = [
        str(RWEAWE),
        "render-web",
        "--backend",
        "chrome",
        "--chrome",
        str(chrome),
        "--input",
        str(PROJECT / "index.html"),
        "--output",
        str(output),
        "--width",
        str(WIDTH),
        "--height",
        str(HEIGHT),
        "--fps",
        str(FPS),
        "--frames",
        str(FRAMES),
        "--workers",
        str(workers),
        "--crf",
        "18",
        "--preset",
        "medium",
        "--cache-dir",
        str(cache),
        "--progress-file",
        str(progress),
        "--cancel-file",
        str(cancel),
    ]
    if separate_browsers:
        command.append("--chrome-separate-browsers")
    if capture_mode != "auto":
        command.extend(["--chrome-capture-mode", capture_mode])
    return command


def run_normal(args: list[str], output: Path) -> tuple[float, dict[str, object]]:
    started = time.perf_counter()
    result = subprocess.run(
        args,
        cwd=ROOT,
        text=True,
        encoding="utf-8",
        errors="replace",
        capture_output=True,
        timeout=180,
        check=False,
    )
    wall_ms = (time.perf_counter() - started) * 1000.0
    (output.with_suffix(".log")).write_text(result.stdout + result.stderr, encoding="utf-8")
    if result.returncode != 0:
        raise RuntimeError(f"command failed ({result.returncode}):\n{result.stdout}\n{result.stderr}")
    return wall_ms, json.loads(result.stdout)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--workers", type=int, default=1)
    parser.add_argument("--separate-browsers", action="store_true")
    parser.add_argument(
        "--capture-mode", choices=("auto", "begin-frame", "screenshot"), default="auto"
    )
    args = parser.parse_args()
    if args.workers <= 0:
        parser.error("--workers must be positive")
    if args.workers == 1:
        report_name = "docs/results/chrome-run-control-1080.json"
    else:
        if args.separate_browsers:
            isolation = "separate"
        elif args.capture_mode == "screenshot":
            isolation = "shared"
        else:
            isolation = "auto"
        mode_suffix = "" if args.capture_mode == "auto" else f"-{args.capture_mode}"
        report_name = (
            f"docs/results/chrome-run-control-1080-{args.workers}w-{isolation}{mode_suffix}.json"
        )
    report_path = ROOT / report_name
    if not RWEAWE.is_file():
        raise RuntimeError("build target/release/rweave.exe first")
    if ARTIFACTS.exists():
        shutil.rmtree(ARTIFACTS)
    ARTIFACTS.mkdir(parents=True)
    chrome = chrome_path()
    cache = ARTIFACTS / "cache"
    progress = ARTIFACTS / "progress.json"
    cancel = ARTIFACTS / "cancel.marker"
    first_output = ARTIFACTS / "cancelled.mp4"

    started = time.perf_counter()
    process = subprocess.Popen(
        command(
            chrome,
            first_output,
            cache,
            progress,
            cancel,
            args.workers,
            args.separate_browsers,
            args.capture_mode,
        ),
        cwd=ROOT,
        text=True,
        encoding="utf-8",
        errors="replace",
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    cancellation_progress = None
    deadline = time.time() + 60
    while time.time() < deadline and process.poll() is None:
        snapshot = read_json(progress)
        if (
            snapshot
            and snapshot.get("state") == "running"
            and int(snapshot.get("frames_ready", 0)) >= CANCEL_AT
        ):
            cancel.write_text("stop cooperatively\n", encoding="utf-8")
            cancellation_progress = snapshot
            break
        time.sleep(0.01)
    if cancellation_progress is None:
        process.kill()
        raise RuntimeError("progress never reached the cancellation threshold")
    stdout, stderr = process.communicate(timeout=60)
    cancel_wall_ms = (time.perf_counter() - started) * 1000.0
    if process.returncode == 0 or "render cancelled" not in stderr:
        raise RuntimeError(f"render did not cancel as requested:\n{stdout}\n{stderr}")
    if first_output.exists():
        raise RuntimeError("cancelled render published an output file")
    cancelled_state = read_json(progress)
    if not cancelled_state or cancelled_state.get("state") != "cancelled":
        raise RuntimeError(f"final cancellation progress was invalid: {cancelled_state}")
    (ARTIFACTS / "cancelled-progress.json").write_text(
        json.dumps(cancelled_state, indent=2) + "\n", encoding="utf-8"
    )
    cached_frames = sorted(cache.glob("chrome-png-v1/*/*.png"))
    if len(cached_frames) < CANCEL_AT:
        raise RuntimeError(f"only {len(cached_frames)} checkpoints survived cancellation")

    corrupt_frame = cached_frames[0]
    original_hash = sha256(corrupt_frame)
    corrupt_frame.write_bytes(b"intentional checkpoint corruption")
    injected_hash = sha256(corrupt_frame)
    cancel.unlink()

    resumed_output = ARTIFACTS / "resumed.mp4"
    resume_wall_ms, resume_receipt = run_normal(
        command(
            chrome,
            resumed_output,
            cache,
            progress,
            cancel,
            args.workers,
            args.separate_browsers,
            args.capture_mode,
        ),
        resumed_output,
    )
    completed_progress = read_json(progress)
    if not completed_progress or completed_progress.get("state") != "completed":
        raise RuntimeError(f"resumed progress was not completed: {completed_progress}")
    if resume_receipt.get("checkpoint_repairs") != 1:
        raise RuntimeError(f"resume did not repair exactly one checkpoint: {resume_receipt}")
    if resume_receipt.get("cache_hits", 0) <= 0 or resume_receipt.get("cache_misses", 0) <= 0:
        raise RuntimeError(f"resume did not mix hits and misses: {resume_receipt}")

    cache_output = ARTIFACTS / "cache-only.mp4"
    cache_wall_ms, cache_receipt = run_normal(
        command(
            chrome,
            cache_output,
            cache,
            progress,
            cancel,
            args.workers,
            args.separate_browsers,
            args.capture_mode,
        ),
        cache_output,
    )
    if cache_receipt.get("cache_hits") != FRAMES or cache_receipt.get("cache_misses") != 0:
        raise RuntimeError(f"cache-only run did not reuse every frame: {cache_receipt}")
    if cache_receipt.get("chrome_startup_ms") != 0:
        raise RuntimeError(f"cache-only run unexpectedly launched Chrome: {cache_receipt}")

    hashes = [sha256(resumed_output), sha256(cache_output)]
    if hashes[0] != hashes[1]:
        raise RuntimeError(f"resumed and cache-only outputs differ: {hashes}")
    for output in (resumed_output, cache_output):
        subprocess.run(
            ["ffmpeg", "-v", "error", "-i", str(output), "-f", "null", "-"],
            cwd=ROOT,
            check=True,
            capture_output=True,
        )

    all_frames = sorted(cache.glob("chrome-png-v1/*/*.png"))
    all_digests = sorted(cache.glob("chrome-png-v1/*/*.sha256"))
    if len(all_frames) != FRAMES or len(all_digests) != FRAMES:
        raise RuntimeError(f"checkpoint set is incomplete: {len(all_frames)} PNG / {len(all_digests)} digest")
    report = {
        "schema": "renderweave.chrome-run-control-probe.v1",
        "result": "passed",
        "scope": {
            "width": WIDTH,
            "height": HEIGHT,
            "fps": FPS,
            "frames": FRAMES,
            "workers": args.workers,
            "renderweave_browser_processes": (
                "shared" if resume_receipt.get("shared_browser_pool") else "separate"
            ),
            "renderweave_capture_mode": args.capture_mode,
            "cancel_at_frames_threshold": CANCEL_AT,
        },
        "inputs": {
            "rweave_binary_sha256": sha256(RWEAWE),
            "browser_path": str(chrome),
            "browser_sha256": sha256(chrome),
            "project_entry_sha256": sha256(PROJECT / "index.html"),
            "three_path_tracer_bundle_sha256": sha256(PROJECT / "assets/vendor/three-path-tracer.min.js"),
        },
        "cancellation": {
            "wall_ms": round(cancel_wall_ms, 3),
            "progress_at_cancel": cancellation_progress,
            "final_progress": cancelled_state,
            "output_published": first_output.exists(),
            "checkpoints_surviving": len(cached_frames),
        },
        "corruption": {
            "frame": str(corrupt_frame.relative_to(ARTIFACTS)),
            "original_sha256": original_hash,
            "injected_bytes_sha256": injected_hash,
        },
        "resume": {
            "wall_ms": round(resume_wall_ms, 3),
            "receipt": resume_receipt,
            "completed_progress": completed_progress,
        },
        "cache_only": {"wall_ms": round(cache_wall_ms, 3), "receipt": cache_receipt},
        "outputs": {
            "resumed_sha256": hashes[0],
            "cache_only_sha256": hashes[1],
            "byte_identical": hashes[0] == hashes[1],
            "both_decode": True,
        },
        "checkpoints": {"frames": len(all_frames), "digests": len(all_digests)},
    }
    report_path.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()

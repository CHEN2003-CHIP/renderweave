#!/usr/bin/env python3
"""Verify cross-process key locking, lock wait progress, reuse and budget eviction."""

from __future__ import annotations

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
ARTIFACTS = ROOT / "target/external-acceptance/chrome-cache-coordination-probe"
REPORT = ROOT / "docs/results/chrome-cache-coordination-1080.json"
FRAMES = 60
FPS = 30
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


def directory_size(path: Path) -> int:
    return sum(item.stat().st_size for item in path.rglob("*") if item.is_file())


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
    *,
    frames: int = FRAMES,
    capture_mode: str = "auto",
    max_bytes: int | None = None,
) -> list[str]:
    result = [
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
        str(frames),
        "--workers",
        "2",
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
        "--chrome-capture-mode",
        capture_mode,
    ]
    if max_bytes is not None:
        result.extend(["--cache-max-bytes", str(max_bytes)])
    return result


def run_complete(args: list[str], log: Path) -> tuple[float, dict[str, object]]:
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
    log.write_text(result.stdout + result.stderr, encoding="utf-8")
    if result.returncode != 0:
        raise RuntimeError(f"command failed ({result.returncode}):\n{result.stdout}\n{result.stderr}")
    return wall_ms, json.loads(result.stdout)


def main() -> None:
    if not RWEAWE.is_file():
        raise RuntimeError("build target/release/rweave.exe first")
    if ARTIFACTS.exists():
        shutil.rmtree(ARTIFACTS)
    ARTIFACTS.mkdir(parents=True)
    chrome = chrome_path()
    cache = ARTIFACTS / "cache"
    progress_a = ARTIFACTS / "progress-a.json"
    progress_b = ARTIFACTS / "progress-b.json"
    cancel_a = ARTIFACTS / "cancel-a.marker"
    cancel_b = ARTIFACTS / "cancel-b.marker"
    output_a = ARTIFACTS / "a.mp4"
    output_b = ARTIFACTS / "b.mp4"
    args_a = command(chrome, output_a, cache, progress_a, cancel_a)
    args_b = command(chrome, output_b, cache, progress_b, cancel_b)

    started_a = time.perf_counter()
    process_a = subprocess.Popen(
        args_a,
        cwd=ROOT,
        text=True,
        encoding="utf-8",
        errors="replace",
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    deadline = time.time() + 60
    while time.time() < deadline:
        snapshot = read_json(progress_a)
        if snapshot and int(snapshot.get("frames_ready", 0)) >= 8:
            break
        if process_a.poll() is not None:
            raise RuntimeError("primary render ended before the concurrency threshold")
        time.sleep(0.01)
    else:
        process_a.kill()
        raise RuntimeError("primary render never reached the concurrency threshold")

    started_b = time.perf_counter()
    process_b = subprocess.Popen(
        args_b,
        cwd=ROOT,
        text=True,
        encoding="utf-8",
        errors="replace",
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    waiting_snapshot = None
    deadline = time.time() + 30
    while time.time() < deadline and process_b.poll() is None:
        snapshot = read_json(progress_b)
        if snapshot and snapshot.get("phase") == "waiting_for_checkpoint_lock":
            waiting_snapshot = snapshot
            break
        time.sleep(0.01)
    stdout_a, stderr_a = process_a.communicate(timeout=180)
    wall_a = (time.perf_counter() - started_a) * 1000.0
    stdout_b, stderr_b = process_b.communicate(timeout=180)
    wall_b = (time.perf_counter() - started_b) * 1000.0
    if process_a.returncode != 0 or process_b.returncode != 0:
        raise RuntimeError(f"paired render failed:\n{stdout_a}{stderr_a}\n{stdout_b}{stderr_b}")
    if waiting_snapshot is None:
        raise RuntimeError("second process never reported waiting for the same-key lease")
    receipt_a = json.loads(stdout_a)
    receipt_b = json.loads(stdout_b)
    if not (
        receipt_a["cache_hits"] == 0
        and receipt_a["cache_misses"] == FRAMES
        and receipt_b["cache_hits"] == FRAMES
        and receipt_b["cache_misses"] == 0
        and receipt_b["chrome_startup_ms"] == 0
        and receipt_b["workers_launched"] == 0
    ):
        raise RuntimeError(f"cross-process reuse contract failed: {receipt_a} / {receipt_b}")
    if receipt_a["checkpoint_key"] != receipt_b["checkpoint_key"]:
        raise RuntimeError("paired processes computed different checkpoint keys")
    if sha256(output_a) != sha256(output_b):
        raise RuntimeError("paired outputs differ")

    primary_key = receipt_a["checkpoint_key"]
    primary_dir = cache / "chrome-png-v1" / primary_key
    primary_bytes = directory_size(primary_dir)
    old_output = ARTIFACTS / "old-screenshot.mp4"
    old_progress = ARTIFACTS / "progress-old.json"
    old_cancel = ARTIFACTS / "cancel-old.marker"
    old_wall, old_receipt = run_complete(
        command(
            chrome,
            old_output,
            cache,
            old_progress,
            old_cancel,
            frames=12,
            capture_mode="screenshot",
        ),
        ARTIFACTS / "old.log",
    )
    old_key = old_receipt["checkpoint_key"]
    old_dir = cache / "chrome-png-v1" / old_key
    old_bytes = directory_size(old_dir)
    if old_key == primary_key:
        raise RuntimeError("capture protocol did not produce a distinct checkpoint key")

    pruned_output = ARTIFACTS / "pruned.mp4"
    pruned_progress = ARTIFACTS / "progress-pruned.json"
    pruned_cancel = ARTIFACTS / "cancel-pruned.marker"
    pruned_wall, pruned_receipt = run_complete(
        command(
            chrome,
            pruned_output,
            cache,
            pruned_progress,
            pruned_cancel,
            max_bytes=primary_bytes,
        ),
        ARTIFACTS / "pruned.log",
    )
    if old_dir.exists():
        raise RuntimeError("old inactive key was not evicted")
    if not primary_dir.exists() or pruned_receipt["cache_evicted_keys"] != 1:
        raise RuntimeError(f"eviction accounting failed: {pruned_receipt}")
    if sha256(pruned_output) != sha256(output_a):
        raise RuntimeError("pruned cache-run output differs")

    report = {
        "schema": "renderweave.chrome-cache-coordination-probe.v1",
        "result": "passed",
        "scope": {"width": WIDTH, "height": HEIGHT, "fps": FPS, "frames": FRAMES, "workers": 2},
        "inputs": {
            "rweave_binary_sha256": sha256(RWEAWE),
            "browser_sha256": sha256(chrome),
            "project_entry_sha256": sha256(PROJECT / "index.html"),
        },
        "same_key_processes": {
            "primary_wall_ms": round(wall_a, 3),
            "primary_receipt": receipt_a,
            "waiter_wall_ms": round(wall_b, 3),
            "waiter_waiting_progress": waiting_snapshot,
            "waiter_receipt": receipt_b,
            "outputs_byte_identical": True,
        },
        "eviction": {
            "old_key": old_key,
            "old_key_bytes": old_bytes,
            "old_render_wall_ms": round(old_wall, 3),
            "old_receipt": old_receipt,
            "primary_key": primary_key,
            "primary_bytes": primary_bytes,
            "pruned_wall_ms": round(pruned_wall, 3),
            "pruned_receipt": pruned_receipt,
            "old_key_exists": old_dir.exists(),
            "primary_key_exists": primary_dir.exists(),
            "output_byte_identical": True,
        },
    }
    REPORT.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()

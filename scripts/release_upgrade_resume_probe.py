#!/usr/bin/env python3
"""Verify a newer public binary can validate and resume an older release's cache."""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import time


ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "fixtures/web/chrome-backend-seek.html"
REPORT = ROOT / "docs/results/release-upgrade-rc16-to-rc17.json"


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def command(cli: Path, chrome: Path, output: Path, cache: Path, disable_sandbox: bool) -> list[str]:
    args = [
        str(cli.resolve()), "render-web", "--backend", "chrome", "--chrome", str(chrome.resolve()),
        "--input", str(FIXTURE), "--output", str(output.resolve()), "--width", "64", "--height", "36",
        "--fps", "30", "--frames", "180", "--workers", "2", "--cache-dir", str(cache.resolve()),
        "--cache-max-bytes", "0", "--chunk-frames", "15", "--encode-workers", "2",
        "--chrome-capture-mode", "screenshot",
    ]
    if disable_sandbox:
        args.append("--chrome-disable-sandbox")
    return args


def run_json(args: dict[str, object]) -> tuple[dict, dict[str, object]]:
    completed = subprocess.run(args, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, timeout=180)
    if completed.returncode != 0:
        raise RuntimeError(
            f"command failed with exit code {completed.returncode}: {args!r}\n"
            f"stdout:\n{completed.stdout}\nstderr:\n{completed.stderr}"
        )
    return json.loads(completed.stdout), {"command": args}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--old-cli", type=Path, required=True)
    parser.add_argument("--new-cli", type=Path, required=True)
    parser.add_argument("--chrome", type=Path, required=True)
    parser.add_argument("--chrome-disable-sandbox", action="store_true")
    parser.add_argument("--from-version", default="v0.1.0-rc.16")
    parser.add_argument("--to-version", default="v0.1.0-rc.17")
    parser.add_argument("--platform", default="windows-x86_64")
    parser.add_argument("--report", type=Path, default=REPORT)
    args = parser.parse_args()
    for required in (args.old_cli, args.new_cli, args.chrome, FIXTURE):
        if not required.is_file():
            parser.error(f"missing prerequisite: {required}")
    artifacts = ROOT / "target/external-acceptance" / f"upgrade-resume-{time.time_ns()}"
    artifacts.mkdir(parents=True)
    shared_cache = artifacts / "shared-cache"
    partial_output = artifacts / "old-cancelled.mp4"
    progress = artifacts / "progress.json"
    cancel = artifacts / "cancel.marker"
    old_command = command(args.old_cli, args.chrome, partial_output, shared_cache, args.chrome_disable_sandbox) + [
        "--progress-file", str(progress.resolve()), "--cancel-file", str(cancel.resolve())
    ]
    old = subprocess.Popen(old_command, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    started = time.monotonic()
    observed = None
    while time.monotonic() - started < 60 and old.poll() is None:
        try:
            observed = json.loads(progress.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            observed = None
        if observed and observed.get("frames_ready", 0) >= 24 and observed.get("frames_ready", 0) < 180:
            cancel.write_text("upgrade resume probe\n", encoding="utf-8")
            break
        time.sleep(0.02)
    else:
        old.kill()
        raise RuntimeError("old release did not expose an in-flight frame boundary")
    old_stdout, old_stderr = old.communicate(timeout=60)
    old_progress = json.loads(progress.read_text(encoding="utf-8"))
    if old.returncode == 0 or partial_output.exists() or old_progress.get("state") != "cancelled":
        raise RuntimeError(f"old release cancellation was not clean: {old.returncode} {old_stdout} {old_stderr}")
    cancel.unlink()
    cached_pngs = len(list(shared_cache.rglob("*.png")))
    resumed_output = artifacts / "new-resumed.mp4"
    resumed, _ = run_json(command(args.new_cli, args.chrome, resumed_output, shared_cache, args.chrome_disable_sandbox))
    warm_output = artifacts / "new-fully-cached.mp4"
    warm, _ = run_json(command(args.new_cli, args.chrome, warm_output, shared_cache, args.chrome_disable_sandbox))
    baseline_output = artifacts / "new-baseline.mp4"
    baseline, _ = run_json(command(args.new_cli, args.chrome, baseline_output, artifacts / "baseline-cache", args.chrome_disable_sandbox))
    hashes = [sha256(path) for path in (resumed_output, warm_output, baseline_output)]
    checks = {
        "old_cancelled_without_output": old.returncode != 0 and not partial_output.exists(),
        "old_cache_has_frames": cached_pngs >= 24,
        "new_reused_old_cache": resumed.get("cache_hits", 0) >= 24,
        "fully_cached_run_launched_no_browser": warm.get("workers_launched") == 0,
        "all_outputs_byte_identical": len(set(hashes)) == 1,
    }
    report = {
        "schema": "renderweave.release-upgrade-resume.v1",
        "result": "passed" if all(checks.values()) else "failed",
        "from_version": args.from_version,
        "to_version": args.to_version,
        "platform": args.platform,
        "binaries": {
            "old_sha256": sha256(args.old_cli),
            "new_sha256": sha256(args.new_cli),
            "chrome_sha256": sha256(args.chrome),
        },
        "controls": {"width": 64, "height": 36, "frames": 180, "workers": 2, "chunk_frames": 15},
        "old_attempt": {
            "exit_code": old.returncode,
            "published_output": partial_output.exists(),
            "observed_progress": observed,
            "final_progress": old_progress,
            "stderr": old_stderr.strip(),
            "cached_png_files": cached_pngs,
        },
        "new_resume": resumed,
        "new_fully_cached": warm,
        "new_baseline": baseline,
        "outputs": {"resumed": hashes[0], "fully_cached": hashes[1], "baseline": hashes[2]},
        "checks": checks,
        "limitations": [
            f"one upgrade direction on {args.platform}",
            "PNG checkpoint and encoded-segment interoperability only; no downgrade claim",
        ],
    }
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"result": report["result"], "cached_pngs": cached_pngs, "resume_cache_hits": resumed.get("cache_hits"), "warm_workers_launched": warm.get("workers_launched"), "outputs_identical": len(set(hashes)) == 1}, indent=2))
    if report["result"] != "passed":
        raise SystemExit(1)


if __name__ == "__main__":
    main()

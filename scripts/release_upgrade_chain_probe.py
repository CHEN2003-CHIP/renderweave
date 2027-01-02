#!/usr/bin/env python3
"""Exercise RC14 -> RC15 -> RC16 cache interoperability with corruption repair."""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import time


ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "fixtures/web/chrome-backend-seek.html"
REPORT = ROOT / "docs/results/release-upgrade-chain-rc14-to-rc16.json"


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def command(cli: Path, chrome: Path, output: Path, cache: Path) -> list[str]:
    return [
        str(cli.resolve()), "render-web", "--backend", "chrome", "--chrome", str(chrome.resolve()),
        "--input", str(FIXTURE), "--output", str(output.resolve()), "--width", "64", "--height", "36",
        "--fps", "30", "--frames", "180", "--workers", "2", "--cache-dir", str(cache.resolve()),
        "--cache-max-bytes", "0", "--chunk-frames", "15", "--encode-workers", "2",
        "--chrome-capture-mode", "screenshot",
    ]


def cancelled_run(cli: Path, chrome: Path, output: Path, cache: Path, artifacts: Path,
                  label: str, target_frames: int) -> dict[str, object]:
    progress = artifacts / f"{label}-progress.json"
    cancel = artifacts / f"{label}-cancel.marker"
    args = command(cli, chrome, output, cache) + [
        "--progress-file", str(progress.resolve()), "--cancel-file", str(cancel.resolve())
    ]
    process = subprocess.Popen(args, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    deadline = time.monotonic() + 60
    observed = None
    while time.monotonic() < deadline and process.poll() is None:
        try:
            observed = json.loads(progress.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            observed = None
        ready = observed.get("frames_ready", 0) if observed else 0
        if ready >= target_frames and ready < 180:
            cancel.write_text(f"{label} upgrade chain probe\n", encoding="utf-8")
            break
        time.sleep(0.02)
    else:
        process.kill()
        raise RuntimeError(f"{label} did not expose a cancellable checkpoint boundary")
    stdout, stderr = process.communicate(timeout=60)
    final = json.loads(progress.read_text(encoding="utf-8"))
    if process.returncode == 0 or output.exists() or final.get("state") != "cancelled":
        raise RuntimeError(f"{label} cancellation was not clean: {stdout} {stderr}")
    return {
        "exit_code": process.returncode, "published_output": output.exists(),
        "observed_progress": observed, "final_progress": final,
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--rc14-cli", type=Path, required=True)
    parser.add_argument("--rc15-cli", type=Path, required=True)
    parser.add_argument("--rc16-cli", type=Path, required=True)
    parser.add_argument("--chrome", type=Path, required=True)
    parser.add_argument("--report", type=Path, default=REPORT)
    args = parser.parse_args()
    for required in (args.rc14_cli, args.rc15_cli, args.rc16_cli, args.chrome, FIXTURE):
        if not required.is_file():
            parser.error(f"missing prerequisite: {required}")
    artifacts = ROOT / "target/external-acceptance" / f"upgrade-chain-{time.time_ns()}"
    artifacts.mkdir(parents=True)
    cache = artifacts / "shared-cache"
    rc14 = cancelled_run(args.rc14_cli, args.chrome, artifacts / "rc14.mp4", cache, artifacts, "rc14", 16)
    cached_after_rc14 = len(list(cache.rglob("*.png")))
    target_rc15 = min(170, cached_after_rc14 + 16)
    rc15 = cancelled_run(args.rc15_cli, args.chrome, artifacts / "rc15.mp4", cache, artifacts, "rc15", target_rc15)
    cached_after_rc15 = len(list(cache.rglob("*.png")))
    corrupt = sorted(cache.rglob("*.png"))[0]
    corrupt.write_bytes(b"corrupt upgrade-chain cache frame\n")
    resumed_output = artifacts / "rc16-resumed.mp4"
    resumed = json.loads(subprocess.run(command(args.rc16_cli, args.chrome, resumed_output, cache), cwd=ROOT, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, timeout=180).stdout)
    warm_output = artifacts / "rc16-warm.mp4"
    warm = json.loads(subprocess.run(command(args.rc16_cli, args.chrome, warm_output, cache), cwd=ROOT, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, timeout=180).stdout)
    baseline_output = artifacts / "rc16-baseline.mp4"
    baseline = json.loads(subprocess.run(command(args.rc16_cli, args.chrome, baseline_output, artifacts / "baseline-cache"), cwd=ROOT, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, timeout=180).stdout)
    hashes = [sha256(path) for path in (resumed_output, warm_output, baseline_output)]
    expected_resume_hits = cached_after_rc15 - 1
    checks = {
        "rc14_and_rc15_stopped_without_output": not rc14["published_output"] and not rc15["published_output"],
        "checkpoints_grew_across_versions": cached_after_rc15 > cached_after_rc14,
        "rc16_verified_old_frames_and_repaired_corruption": resumed.get("cache_hits") == expected_resume_hits and resumed.get("checkpoint_repairs") == 1,
        "warm_run_avoided_browser": warm.get("workers_launched") == 0 and warm.get("cache_hits") == 180,
        "all_outputs_byte_identical": len(set(hashes)) == 1,
    }
    report = {
        "schema": "renderweave.release-upgrade-chain.v1",
        "result": "passed" if all(checks.values()) else "failed",
        "versions": ["v0.1.0-rc.14", "v0.1.0-rc.15", "v0.1.0-rc.16"],
        "platform": "windows-x86_64",
        "binaries": {name: sha256(cli) for name, cli in (("rc14", args.rc14_cli), ("rc15", args.rc15_cli), ("rc16", args.rc16_cli), ("chrome", args.chrome))},
        "old_attempts": {"rc14": rc14, "rc15": rc15},
        "cache": {"after_rc14": cached_after_rc14, "after_rc15": cached_after_rc15, "corrupted_path": str(corrupt.relative_to(artifacts)).replace("\\", "/")},
        "rc16_resume": resumed, "rc16_warm": warm, "rc16_baseline": baseline,
        "outputs": {"resumed": hashes[0], "warm": hashes[1], "baseline": hashes[2]},
        "checks": checks,
        "limitations": ["Windows continuous upgrade direction only", "one deliberate corruption injection; no downgrade claim"],
    }
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"result": report["result"], "cache": report["cache"], "resume": {"hits": resumed.get("cache_hits"), "misses": resumed.get("cache_misses"), "repairs": resumed.get("checkpoint_repairs")}, "warm_workers": warm.get("workers_launched"), "checks": checks}, indent=2))
    if report["result"] != "passed":
        raise SystemExit(1)


if __name__ == "__main__":
    main()

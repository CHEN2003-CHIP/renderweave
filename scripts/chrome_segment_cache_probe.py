#!/usr/bin/env python3
"""Verify content-addressed segment invalidation and whole-video cache reuse."""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
import shutil
import subprocess


ROOT = Path(__file__).resolve().parents[1]
HYPERFRAMES = ROOT / "target/tools/npm-cache/_npx/5755502c08473b0d/node_modules/hyperframes/bin/hyperframes.mjs"
RWEAWE = ROOT / "target/release/rweave.exe"
ARTIFACTS = ROOT / "target/external-acceptance/chrome-segment-cache-probe"
REPORT = ROOT / "docs/results/chrome-segment-cache-probe.json"
WIDTH = 160
HEIGHT = 90
FPS = 4
FRAMES = 12
CHUNK = 4


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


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


def write_project(project: Path, late_color: str) -> None:
    project.mkdir(parents=True, exist_ok=True)
    (project / "variant.js").write_text(
        "window.__colorProbe = { cutover: 1.0, early: 'rgb(34, 197, 94)', "
        f"late: '{late_color}' }};\n",
        encoding="utf-8",
    )
    (project / "index.html").write_text(
        """<!doctype html><html><body style="margin:0;background:#000">
<div id="frame" style="position:fixed;inset:0;background:#000"></div>
<script src="variant.js"></script><script>
window.addEventListener('hf-seek', event => {
  const time = event.detail.time;
  event.detail.waitUntil(new Promise(resolve => setTimeout(() => {
    document.getElementById('frame').style.background =
      time < window.__colorProbe.cutover ? window.__colorProbe.early : window.__colorProbe.late;
    document.getElementById('frame').style.transform = `translateX(${time * 10}px)`;
    resolve();
  }, 2)));
});
</script></body></html>""",
        encoding="utf-8",
    )


def run(chrome: Path, project: Path, output: Path, cache: Path, log: Path) -> dict[str, object]:
    result = subprocess.run(
        [
            str(RWEAWE),
            "render-web",
            "--backend",
            "chrome",
            "--chrome",
            str(chrome),
            "--input",
            str(project / "index.html"),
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
            "2",
            "--crf",
            "18",
            "--preset",
            "medium",
            "--cache-dir",
            str(cache),
            "--chunk-frames",
            str(CHUNK),
            "--encode-workers",
            "2",
            "--chrome-capture-mode",
            "screenshot",
        ],
        cwd=ROOT,
        text=True,
        encoding="utf-8",
        errors="replace",
        capture_output=True,
        timeout=120,
        check=False,
    )
    log.write_text(result.stdout + result.stderr, encoding="utf-8")
    if result.returncode != 0:
        raise RuntimeError(f"render failed: {result.stdout}\n{result.stderr}")
    return json.loads(result.stdout)


def main() -> None:
    if not RWEAWE.is_file():
        raise RuntimeError("build target/release/rweave.exe first")
    if ARTIFACTS.exists():
        shutil.rmtree(ARTIFACTS)
    project = ARTIFACTS / "project"
    cache = ARTIFACTS / "cache"
    project.mkdir(parents=True)
    chrome = chrome_path()
    write_project(project, "rgb(37, 99, 235)")
    output_v1 = ARTIFACTS / "v1.mp4"
    receipt_v1 = run(chrome, project, output_v1, cache, ARTIFACTS / "v1.log")
    if receipt_v1["encode_workers"] != 2:
        raise RuntimeError(f"encode worker request was not reported: {receipt_v1}")
    if receipt_v1["segments_reused"] != 0 or receipt_v1["segments_created"] != 3:
        raise RuntimeError(f"v1 segment accounting failed: {receipt_v1}")

    write_project(project, "rgb(239, 68, 68)")
    output_v2 = ARTIFACTS / "v2.mp4"
    receipt_v2 = run(chrome, project, output_v2, cache, ARTIFACTS / "v2.log")
    if (
        receipt_v2["cache_hits"] != 0
        or receipt_v2["segments_reused"] != 1
        or receipt_v2["segments_created"] != 2
    ):
        raise RuntimeError(f"local invalidation failed: {receipt_v2}")
    if receipt_v2["checkpoint_key"] == receipt_v1["checkpoint_key"]:
        raise RuntimeError("project modification did not rotate the checkpoint key")

    output_v2_cached = ARTIFACTS / "v2-cached.mp4"
    receipt_v2_cached = run(
        chrome, project, output_v2_cached, cache, ARTIFACTS / "v2-cached.log"
    )
    if (
        receipt_v2_cached["cache_hits"] != FRAMES
        or receipt_v2_cached["segments_reused"] != 3
        or receipt_v2_cached["segments_created"] != 0
        or receipt_v2_cached["browser_processes_launched"] != 0
    ):
        raise RuntimeError(f"full cache reuse failed: {receipt_v2_cached}")

    hashes = [sha256(output_v1), sha256(output_v2), sha256(output_v2_cached)]
    if hashes[0] == hashes[1] or hashes[1] != hashes[2]:
        raise RuntimeError(f"output hashes do not reflect expected change/reuse: {hashes}")
    for output in (output_v1, output_v2, output_v2_cached):
        subprocess.run(
            ["ffmpeg", "-v", "error", "-i", str(output), "-f", "null", "-"],
            cwd=ROOT,
            check=True,
            capture_output=True,
        )
    segments = sorted(cache.glob("chrome-segments-v1/*.mp4"))
    digests = sorted(cache.glob("chrome-segments-v1/*.sha256"))
    if len(segments) != 5 or len(digests) != 5:
        raise RuntimeError(f"unexpected segment cache contents: {len(segments)} / {len(digests)}")

    report = {
        "schema": "renderweave.chrome-segment-cache-probe.v1",
        "result": "passed",
        "scope": {"width": WIDTH, "height": HEIGHT, "fps": FPS, "frames": FRAMES, "chunk_frames": CHUNK},
        "inputs": {"rweave_binary_sha256": sha256(RWEAWE), "browser_sha256": sha256(chrome)},
        "v1": receipt_v1,
        "modified_project": receipt_v2,
        "modified_project_all_cached": receipt_v2_cached,
        "outputs": {
            "v1_sha256": hashes[0],
            "v2_sha256": hashes[1],
            "v2_cached_sha256": hashes[2],
            "v1_differs_from_v2": True,
            "v2_cache_identical": True,
            "all_decode": True,
        },
        "segment_cache": {"mp4_files": len(segments), "digest_files": len(digests)},
        "limits": [
            "The project-tree change rotates the checkpoint key, so all 12 PNG frames are recaptured; only encoded segments reuse pixel identity.",
        ],
    }
    REPORT.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()

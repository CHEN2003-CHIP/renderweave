#!/usr/bin/env python3
"""Verify allowlisted HTTPS fetch, pinned caching and execution in two fresh processes."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import time
from pathlib import Path

from PIL import Image


REMOTE = "https://unpkg.com/gsap@3.14.2/dist/gsap.min.js"
PAGE = """<!doctype html><style>
html,body{margin:0;width:100%;height:100%;background:#000}
#box{position:absolute;left:10px;top:10px;width:24px;height:20px;background:#22c55e}
</style><div id="box"></div>
<script src="__REMOTE__"></script><script>
if (typeof gsap !== 'object' && typeof gsap !== 'function') throw new Error('remote GSAP did not execute');
gsap.set('#box', { x: 20 });
</script>"""


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/debug/rweave.exe")
    parser.add_argument("--output-dir", default="target/evidence/https-remote-script")
    parser.add_argument("--result", default="docs/results/https-remote-script.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    output = (root / arguments.output_dir).resolve()
    if output.exists():
        shutil.rmtree(output)
    output.mkdir(parents=True)
    page = output / "page.html"
    page.write_text(PAGE.replace("__REMOTE__", REMOTE), encoding="utf-8")
    cache = output / "cache"
    environment = dict(os.environ)
    environment["RW_NETWORK_ALLOW"] = "unpkg.com"
    environment["RW_ASSET_CACHE_DIR"] = str(cache)
    environment.pop("RW_NETWORK_REFRESH", None)
    runs = []
    for index in (1, 2):
        image = output / f"run-{index}.png"
        started = time.perf_counter()
        completed = subprocess.run(
                [
                    str(cli),
                    "render-web-preview",
                    "--input",
                    str(page),
                    "--output",
                    str(image),
                    "--width",
                    "80",
                    "--height",
                    "40",
                    "--time",
                    "0",
                ],
                capture_output=True,
                text=True,
                timeout=30,
                env=environment,
            )
        if completed.returncode != 0:
            raise RuntimeError(f"render run {index} failed: {completed.stderr.strip()}")
        receipt = json.loads(completed.stdout)
        pixel = Image.open(image).convert("RGB").getpixel((40, 20))
        if pixel != (34, 197, 94):
            raise RuntimeError(f"remote GSAP did not move the box: {pixel}")
        runs.append(
            {
                "run": index,
                "receipt": receipt,
                "external_wall_ms": (time.perf_counter() - started) * 1000,
                "image_sha256": digest(image),
                "moved_box_pixel": list(pixel),
            }
        )
    cache_files = sorted(path for path in cache.iterdir() if path.is_file())
    bodies = [path for path in cache_files if path.suffix == ".bin"]
    if len(bodies) != 1:
        raise RuntimeError(f"expected one pinned response body, got {bodies}")
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "remote_url": REMOTE,
        "allowlist": "unpkg.com",
        "cache_body_sha256": digest(bodies[0]),
        "cache_files": [path.name for path in cache_files],
        "runs": runs,
        "deterministic": runs[0]["image_sha256"] == runs[1]["image_sha256"],
        "boundary": "One allowlisted HTTPS classic-script asset; redirects remain disabled and this is not arbitrary-site network compatibility",
    }
    result = (root / arguments.result).resolve()
    result.parent.mkdir(parents=True, exist_ok=True)
    result.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

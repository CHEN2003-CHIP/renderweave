#!/usr/bin/env python3
"""Check that installed Chrome maps Canvas WebP quality to different payload sizes."""

from __future__ import annotations

import argparse
import html
import json
import re
import subprocess
import time
from pathlib import Path


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--chrome", default="C:/Program Files/Google/Chrome/Application/chrome.exe"
    )
    parser.add_argument(
        "--result", default="docs/results/chrome-webp-quality-probe.json"
    )
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    chrome = Path(arguments.chrome).resolve()
    if not chrome.exists():
        raise RuntimeError(f"missing Chrome executable: {chrome}")

    script = """
    const canvas = document.createElement('canvas'); canvas.width = 160; canvas.height = 90;
    const context = canvas.getContext('2d');
    const source = context.createImageData(160, 90);
    for (let y = 0; y < 90; y++) for (let x = 0; x < 160; x++) {
      const offset = (y * 160 + x) * 4;
      source.data[offset] = Math.round(24 + x * 1.2 + Math.sin(y * 0.31) * 24);
      source.data[offset + 1] = Math.round(28 + y * 1.8 + Math.cos(x * 0.23) * 20);
      source.data[offset + 2] = Math.round(72 + Math.sin((x + y) * 0.17) * 58);
      source.data[offset + 3] = 255;
    }
    context.putImageData(source, 0, 0);
    const lengths = {};
    for (const quality of [0.1, 0.5, 0.9])
      lengths[quality] = canvas.toDataURL('image/webp', quality).length;
    document.getElementById('out').textContent = JSON.stringify(lengths);
    """
    page = root / "target" / "oracle" / "chrome-webp-quality.html"
    page.parent.mkdir(parents=True, exist_ok=True)
    page.write_text(
        f'<!doctype html><pre id="out"></pre><script>{script}</script>',
        encoding="utf-8",
    )
    profile = root / "target" / "oracle" / "chrome-profile-webp-quality"
    completed = subprocess.run(
        [
            str(chrome),
            "--headless=new",
            "--no-sandbox",
            "--disable-gpu",
            "--no-first-run",
            "--disable-background-networking",
            "--virtual-time-budget=1000",
            f"--user-data-dir={profile}",
            "--dump-dom",
            page.as_uri(),
        ],
        check=True,
        capture_output=True,
        text=True,
        timeout=20,
    )
    match = re.search(r'<pre id="out">(.*?)</pre>', completed.stdout, re.DOTALL)
    if match is None:
        raise RuntimeError("Chrome did not publish the WebP quality probe result")
    lengths = json.loads(html.unescape(match.group(1)))
    ordered = [lengths[str(quality)] for quality in (0.1, 0.5, 0.9)]
    if not ordered[0] < ordered[1] < ordered[2]:
        raise RuntimeError(f"Chrome WebP data-URL lengths are not increasing: {ordered}")
    result = {
        "chrome": chrome.as_posix(),
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "width": 160,
        "height": 90,
        "data_url_chars_by_quality": lengths,
        "boundary": "Installed Chrome headless toDataURL payload lengths for one fixed procedural canvas; not a bitstream or speed comparison",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()

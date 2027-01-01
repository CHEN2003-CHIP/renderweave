#!/usr/bin/env python3
"""Compare local package-import-map execution and pixels with headless Chrome."""

from __future__ import annotations

import argparse
import functools
import hashlib
import http.server
import json
import math
import shutil
import subprocess
import threading
import time
from pathlib import Path

import numpy as np
from PIL import Image


EXPECTED_RESULT = "global|scoped:global|42"
EXPECTED_ORDER = "DOMContentLoaded,classic,fallback:global,math:42,package:scoped:global,root:global,scoped:scoped"


class QuietHandler(http.server.SimpleHTTPRequestHandler):
    extensions_map = {
        **http.server.SimpleHTTPRequestHandler.extensions_map,
        ".mjs": "text/javascript",
    }

    def log_message(self, _format: str, *_args: object) -> None:
        return


def browser_flags(chrome: Path, profile: Path, width: int, height: int) -> list[str]:
    return [
        str(chrome),
        "--headless=new",
        "--no-sandbox",
        "--disable-gpu",
        "--hide-scrollbars",
        "--force-device-scale-factor=1",
        f"--window-size={width},{height}",
        "--run-all-compositor-stages-before-draw",
        "--no-first-run",
        "--disable-background-networking",
        "--enable-logging=stderr",
        "--virtual-time-budget=1000",
        f"--user-data-dir={profile}",
    ]


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/debug/rweave.exe")
    parser.add_argument(
        "--chrome", default="C:/Program Files/Google/Chrome/Application/chrome.exe"
    )
    parser.add_argument("--output-dir", default="target/evidence/package-import-maps")
    parser.add_argument(
        "--result", default="docs/results/package-import-maps-chrome-oracle.json"
    )
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    chrome = Path(arguments.chrome).resolve()
    fixture = root / "fixtures/web/module-package-imports.html"
    output_dir = (root / arguments.output_dir).resolve()
    if output_dir.exists():
        shutil.rmtree(output_dir)
    output_dir.mkdir(parents=True)
    for required in (cli, chrome, fixture):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")

    width, height = 80, 40
    rust = output_dir / "rust.png"
    started = time.perf_counter()
    receipt = json.loads(
        subprocess.run(
            [
                str(cli),
                "render-web-preview",
                "--input",
                str(fixture),
                "--output",
                str(rust),
                "--width",
                str(width),
                "--height",
                str(height),
                "--time",
                "0",
            ],
            check=True,
            capture_output=True,
            text=True,
            timeout=30,
        ).stdout
    )
    wall_ms = (time.perf_counter() - started) * 1000

    handler = functools.partial(QuietHandler, directory=str(fixture.parent))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        url = f"http://127.0.0.1:{server.server_address[1]}/{fixture.name}"
        browser_png = output_dir / "chrome.png"
        subprocess.run(
            browser_flags(chrome, output_dir / "chrome-profile-png", width, height)
            + [f"--screenshot={browser_png}", url],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=30,
        )
        dom_run = subprocess.run(
            browser_flags(chrome, output_dir / "chrome-profile-dom", width, height)
            + ["--dump-dom", url],
            check=True,
            capture_output=True,
            text=True,
            timeout=30,
        )
        dom = dom_run.stdout
        dom_stderr = dom_run.stderr
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)

    if f'data-module-package-result="{EXPECTED_RESULT}"' not in dom:
        raise RuntimeError(f"Chrome package result mismatch: {dom}\n{dom_stderr}")
    if f'data-module-package-order="{EXPECTED_ORDER}"' not in dom:
        raise RuntimeError(f"Chrome package order mismatch: {dom}")
    left = np.asarray(Image.open(rust).convert("RGB"), dtype=np.int16)
    right = np.asarray(Image.open(browser_png).convert("RGB"), dtype=np.int16)
    if left.shape != right.shape:
        raise RuntimeError(f"viewport mismatch: Rust {left.shape}, Chrome {right.shape}")
    difference = np.abs(left - right)
    mse = float(np.mean(difference.astype(np.float64) ** 2))
    center = [20, 15]
    rust_pixel = left[center[1], center[0]].tolist()
    chrome_pixel = right[center[1], center[0]].tolist()
    if rust_pixel != [34, 197, 94] or chrome_pixel != [34, 197, 94]:
        raise RuntimeError(f"final package-module pixels mismatch: {rust_pixel}, {chrome_pixel}")
    if int(np.max(difference)) != 0:
        raise RuntimeError(f"Chrome differs from Rust by {int(np.max(difference))} channel levels")
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "fixture": fixture.relative_to(root).as_posix(),
        "fixture_sha256": hashlib.sha256(fixture.read_bytes()).hexdigest(),
        "viewport": [width, height],
        "dpr": 1,
        "chrome": chrome.as_posix(),
        "module_package_result": EXPECTED_RESULT,
        "module_package_order": EXPECTED_ORDER,
        "rust_pixel": rust_pixel,
        "chrome_pixel": chrome_pixel,
        "channels": int(difference.size),
        "mean_absolute_channel_difference": float(np.mean(difference)),
        "maximum_channel_difference": int(np.max(difference)),
        "psnr_db": None if mse == 0 else 10.0 * math.log10(255.0**2 / mse),
        "receipt": receipt,
        "external_wall_ms": wall_ms,
        "boundary": "Local exact and trailing-slash package imports, scoped fallback, static and literal dynamic .mjs imports. Remote modules/maps, JSON/CSS module attributes and npm-style package resolution are not claimed.",
    }
    result = (root / arguments.result).resolve()
    result.parent.mkdir(parents=True, exist_ok=True)
    result.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

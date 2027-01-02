#!/usr/bin/env python3
"""Compare native CSS container drop-shadow output with the Chrome backend oracle."""

from __future__ import annotations

import argparse
import hashlib
import json
import math
from pathlib import Path
import subprocess
import time

import numpy as np
from PIL import Image


ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "fixtures/web/css-container-drop-shadow.html"
REPORT = ROOT / "docs/results/css-container-drop-shadow.json"


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def render(cli: Path, output: Path, chrome: Path | None = None) -> dict:
    command = [
        str(cli),
        "render-web-preview",
        "--input",
        str(FIXTURE),
        "--output",
        str(output),
        "--width",
        "192",
        "--height",
        "144",
        "--time",
        "0",
    ]
    if chrome is not None:
        command += ["--backend", "chrome", "--chrome", str(chrome)]
    completed = subprocess.run(
        command,
        cwd=ROOT,
        check=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        timeout=60,
    )
    return json.loads(completed.stdout)


def metrics(candidate: Path, reference: Path) -> dict[str, object]:
    actual = np.asarray(Image.open(candidate).convert("RGB"), dtype=np.float64)
    expected = np.asarray(Image.open(reference).convert("RGB"), dtype=np.float64)
    difference = np.abs(actual - expected)
    mse = float(np.mean((actual - expected) ** 2))

    def region(x0: int, y0: int, x1: int, y1: int) -> dict[str, float]:
        selected = difference[y0:y1, x0:x1]
        region_mse = float(np.mean((actual[y0:y1, x0:x1] - expected[y0:y1, x0:x1]) ** 2))
        return {
            "mean_absolute_error": round(float(selected.mean()), 6),
            "psnr_db": round(10.0 * math.log10(255.0**2 / region_mse), 6),
        }

    return {
        "whole_frame_psnr_db": round(10.0 * math.log10(255.0**2 / mse), 6),
        "whole_frame_mean_absolute_error": round(float(difference.mean()), 6),
        "shadow_band": region(25, 85, 165, 115),
        "sticker_body": region(30, 42, 162, 94),
        "samples": {
            "96,45": actual[45, 96].astype(int).tolist(),
            "96,106": actual[106, 96].astype(int).tolist(),
            "96,110": actual[110, 96].astype(int).tolist(),
        },
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--baseline-cli", type=Path, required=True)
    parser.add_argument("--candidate-cli", type=Path, required=True)
    parser.add_argument("--chrome", type=Path, required=True)
    parser.add_argument("--report", type=Path, default=REPORT)
    args = parser.parse_args()
    for required in (args.baseline_cli, args.candidate_cli, args.chrome, FIXTURE):
        if not required.is_file():
            parser.error(f"missing prerequisite: {required}")
    artifacts = ROOT / "target/external-acceptance" / f"css-drop-shadow-oracle-{time.time_ns()}"
    artifacts.mkdir(parents=True)
    baseline_image = artifacts / "baseline.png"
    candidate_image = artifacts / "candidate.png"
    reference_image = artifacts / "chrome.png"
    baseline_receipt = render(args.baseline_cli.resolve(), baseline_image.resolve())
    candidate_receipt = render(args.candidate_cli.resolve(), candidate_image.resolve())
    reference_receipt = render(
        args.baseline_cli.resolve(), reference_image.resolve(), args.chrome.resolve()
    )
    report = {
        "schema": "renderweave.css-container-drop-shadow-oracle.v1",
        "result": "passed",
        "fixture": str(FIXTURE.relative_to(ROOT)).replace("\\", "/"),
        "controls": {"width": 192, "height": 144, "time": 0},
        "executables": {
            "baseline_cli_sha256": sha256(args.baseline_cli),
            "candidate_cli_sha256": sha256(args.candidate_cli),
            "chrome_sha256": sha256(args.chrome),
        },
        "baseline": {"metrics": metrics(baseline_image, reference_image), "receipt": baseline_receipt},
        "candidate": {"metrics": metrics(candidate_image, reference_image), "receipt": candidate_receipt},
        "chrome_reference": {"receipt": reference_receipt},
    }
    minimum_psnr = report["candidate"]["metrics"]["whole_frame_psnr_db"]
    if minimum_psnr < 28.0:
        report["result"] = "failed"
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"result": report["result"], "baseline": report["baseline"]["metrics"], "candidate": report["candidate"]["metrics"]}, indent=2))
    if report["result"] != "passed":
        raise SystemExit(1)


if __name__ == "__main__":
    main()

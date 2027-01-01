#!/usr/bin/env python3
"""Compare dynamic JavaScript FontFace rendering with static CSS @font-face."""

from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import subprocess
import time
from pathlib import Path

import numpy as np


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument("--font", default="assets/fonts/DejaVuSans.ttf")
    parser.add_argument("--output-dir", default="target/evidence/fontface-api")
    parser.add_argument("--result", default="docs/results/fontface-api.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    ffmpeg = (root / arguments.ffmpeg).resolve()
    font = (root / arguments.font).resolve()
    output_dir = (root / arguments.output_dir).resolve()
    if output_dir.exists():
        shutil.rmtree(output_dir)
    output_dir.mkdir(parents=True)
    for required in (cli, ffmpeg, font):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")
    for variant in ("dynamic", "static"):
        (output_dir / variant).mkdir()
        shutil.copyfile(font, output_dir / variant / "font.ttf")

    draw = """const ctx=document.getElementById('canvas').getContext('2d');
        ctx.fillStyle='#102030';ctx.fillRect(0,0,160,90);
        ctx.fillStyle='#f4f8ff';ctx.textBaseline='top';ctx.font='32px ProbeFace';ctx.fillText('Rust Font',8,24);"""
    static_page = output_dir / "static/index.html"
    static_page.write_text(
        """<!doctype html><html><head><style>
        @font-face{font-family:ProbeFace;src:url('font.ttf') format('truetype');font-weight:400;font-style:normal}
        html,body{margin:0;width:160px;height:180px;overflow:hidden;background:#102030}
        #canvas{display:block;width:160px;height:90px}
        #dom{width:160px;height:90px;color:#f4f8ff;font:32px ProbeFace;line-height:90px;white-space:nowrap}
        </style></head><body><canvas id="canvas" width="160" height="90"></canvas><div id="dom">Rust Font</div><script>"""
        + draw
        + "</script></body></html>",
        encoding="utf-8",
    )
    dynamic_page = output_dir / "dynamic/index.html"
    dynamic_page.write_text(
        """<!doctype html><html><head><style>
        html,body{margin:0;width:160px;height:180px;overflow:hidden;background:#102030}
        #canvas{display:block;width:160px;height:90px}
        #dom{width:160px;height:90px;color:#f4f8ff;font:32px ProbeFace;line-height:90px;white-space:nowrap}
        </style></head><body><canvas id="canvas" width="160" height="90"></canvas><div id="dom">Rust Font</div><script>
        const face=new FontFace('ProbeFace','url("font.ttf") format("truetype")',{weight:'400',style:'normal'});
        const temporary=new FontFace('Temporary','url("font.ttf")');
        document.fonts.add(temporary);if(!document.fonts.has(temporary)||document.fonts.size!==1)throw new Error('FontFaceSet add failed');
        if(!document.fonts.delete(temporary)||document.fonts.has(temporary))throw new Error('FontFaceSet delete failed');
        document.fonts.add(face);
        Promise.all([document.fonts.ready,document.fonts.load('32px ProbeFace','Rust Font'),face.loaded]).then(results=>{
          if(face.status!=='loaded'||document.fonts.size!==1||results[1].length!==1||results[1][0]!==face)throw new Error('FontFace load result drifted');
          if(!document.fonts.check('32px ProbeFace','Rust Font'))throw new Error('FontFaceSet check returned false');
          """ + draw + """
        });
        </script></body></html>""",
        encoding="utf-8",
    )
    cache = output_dir / "dynamic/render-cache"

    def render(page: Path, output: Path, cache_dir: Path | None = None):
        command = [
            str(cli),
            "render-web",
            "--input",
            str(page),
            "--output",
            str(output),
            "--width",
            "160",
            "--height",
            "180",
            "--fps",
            "10",
            "--frames",
            "1",
            "--ffmpeg",
            str(ffmpeg),
        ]
        if cache_dir:
            command[-2:-2] = ["--cache-dir", str(cache_dir)]
        started = time.perf_counter()
        completed = subprocess.run(
            command, capture_output=True, text=True, timeout=60
        )
        return completed, (time.perf_counter() - started) * 1000

    dynamic, dynamic_wall = render(
        dynamic_page, output_dir / "dynamic/output.mp4", cache
    )
    static, static_wall = render(static_page, output_dir / "static/output.mp4")
    if dynamic.returncode != 0 or static.returncode != 0:
        raise RuntimeError(
            f"FontFace render failed: dynamic={dynamic.stderr}; static={static.stderr}"
        )
    warm, warm_wall = render(
        dynamic_page, output_dir / "dynamic/warm.mp4", cache
    )
    if warm.returncode != 0:
        raise RuntimeError(f"FontFace warm render failed: {warm.stderr}")
    dynamic_receipt = json.loads(dynamic.stdout)
    static_receipt = json.loads(static.stdout)
    warm_receipt = json.loads(warm.stdout)

    def decode(output: Path) -> np.ndarray:
        raw = subprocess.check_output(
            [
                str(ffmpeg),
                "-v",
                "error",
                "-i",
                str(output),
                "-frames:v",
                "1",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "-",
            ],
            timeout=30,
        )
        return np.frombuffer(raw, dtype=np.uint8).reshape(180, 160, 3)

    dynamic_pixels = decode(output_dir / "dynamic/output.mp4")
    static_pixels = decode(output_dir / "static/output.mp4")
    difference = np.abs(dynamic_pixels.astype(np.int16) - static_pixels.astype(np.int16))
    hashes = {
        "dynamic": hashlib.sha256((output_dir / "dynamic/output.mp4").read_bytes()).hexdigest(),
        "static": hashlib.sha256((output_dir / "static/output.mp4").read_bytes()).hexdigest(),
        "warm": hashlib.sha256((output_dir / "dynamic/warm.mp4").read_bytes()).hexdigest(),
    }
    checks = {
        "dynamic_and_static_mp4_byte_identical": hashes["dynamic"] == hashes["static"],
        "dynamic_and_static_pixels_identical": int(np.max(difference)) == 0,
        "canvas_has_rendered_text": int(np.sum(dynamic_pixels[:90, :, 0] > 100)) > 500,
        "dom_has_rendered_text": int(np.sum(dynamic_pixels[90:, :, 0] > 100)) > 500,
        "warm_cache_hit": bool(warm_receipt["artifact_cache_hit"]),
        "warm_hash_identical": hashes["warm"] == hashes["dynamic"],
    }
    if not all(checks.values()):
        raise RuntimeError(
            f"FontFace checks failed: {json.dumps(checks)}; diff={int(np.max(difference))}; hashes={hashes}"
        )
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.fontface-api-probe.v1",
        "cli": arguments.cli,
        "checks": checks,
        "hashes": hashes,
        "mean_absolute_channel_difference": float(np.mean(difference)),
        "maximum_channel_difference": int(np.max(difference)),
        "dynamic_receipt": dynamic_receipt,
        "static_receipt": static_receipt,
        "warm_receipt": warm_receipt,
        "external_wall_ms": {
            "dynamic": dynamic_wall,
            "static": static_wall,
            "warm": warm_wall,
        },
        "api_contract": {
            "font_face": ["family", "source", "weight", "style", "loaded", "load", "status"],
            "font_face_set": ["add", "delete", "has", "clear", "size", "load", "check", "ready", "entries"],
            "formats": "TTF direct in this probe; Rust registration path also decodes WOFF/WOFF2",
            "paths": ["Canvas 2D dynamic registry", "injected DOM @font-face"],
        },
        "boundary": "Verified local TTF url() FontFace on Canvas and dynamically injected DOM font. HTTP(S) FontFace follows enabled/pinned asset policy but is not separately probed; ArrayBuffer/BufferSource construction, local(), unicode-range selection, descriptors beyond weight/style, font-face deletion DOM/CSS unload and full CSS Font Loading events remain open.",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

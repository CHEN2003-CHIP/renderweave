#!/usr/bin/env python3
"""Verify pinned remote classic scripts and ES module graphs execute offline."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import numpy as np


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", default="target/release/rweave.exe")
    parser.add_argument(
        "--ffmpeg",
        default="target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
    )
    parser.add_argument("--output-dir", default="target/evidence/remote-scripts")
    parser.add_argument("--result", default="docs/results/remote-script-cache.json")
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    cli = (root / arguments.cli).resolve()
    ffmpeg = (root / arguments.ffmpeg).resolve()
    output_dir = (root / arguments.output_dir).resolve()
    if output_dir.exists():
        shutil.rmtree(output_dir)
    output_dir.mkdir(parents=True)
    for required in (cli, ffmpeg):
        if not required.exists():
            raise RuntimeError(f"missing prerequisite: {required}")

    state = {"version": 1, "online": True, "requests": []}

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self) -> None:  # noqa: N802
            state["requests"].append(self.path)
            if not state["online"]:
                self.send_error(503, "offline")
                return
            if self.path == "/classic.js":
                color = "rgb(220,40,40)" if state["version"] == 1 else "rgb(40,80,220)"
                body = f"document.getElementById('classic').style.background='{color}';globalThis.__classicLoaded={state['version']};".encode()
                content_type = "text/javascript"
            elif self.path == "/entry.mjs":
                body = b"import { color } from './dep.mjs'; document.getElementById('module').style.background=color; globalThis.__moduleLoaded=color;"
                content_type = "text/javascript"
            elif self.path == "/dep.mjs":
                color = "rgb(20,200,70)" if state["version"] == 1 else "rgb(230,140,30)"
                body = f"export const color='{color}';".encode()
                content_type = "text/javascript"
            else:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, _format: str, *args: object) -> None:
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    port = server.server_address[1]
    threading.Thread(target=server.serve_forever, daemon=True).start()

    page = output_dir / "page.html"
    page.write_text(
        f"""<!doctype html><html><head><style>
        html,body{{margin:0;width:100%;height:100%;overflow:hidden;background:#101820}}
        .box{{position:absolute;top:20px;width:40px;height:40px}}
        #classic{{left:20px;background:#111}}#module{{left:90px;background:#111}}
        </style><script src="http://127.0.0.1:{port}/classic.js"></script><script type="module" src="http://127.0.0.1:{port}/entry.mjs"></script></head><body><div id="classic" class="box"></div><div id="module" class="box"></div></body></html>""",
        encoding="utf-8",
    )
    asset_cache = output_dir / "asset-cache"
    render_cache = output_dir / "render-cache"

    def render(name: str, *, online: bool, refresh: bool, configured: bool = True):
        state["online"] = online
        output = output_dir / f"{name}.mp4"
        environment = os.environ.copy()
        if configured:
            environment["RW_NETWORK_ALLOW"] = f"127.0.0.1:{port}"
            environment["RW_ASSET_CACHE_DIR"] = str(asset_cache)
        else:
            environment.pop("RW_NETWORK_ALLOW", None)
            environment.pop("RW_ASSET_CACHE_DIR", None)
        if refresh:
            environment["RW_NETWORK_REFRESH"] = "1"
        else:
            environment.pop("RW_NETWORK_REFRESH", None)
        started = time.perf_counter()
        completed = subprocess.run(
            [
                str(cli),
                "render-web",
                "--input",
                str(page),
                "--output",
                str(output),
                "--width",
                "160",
                "--height",
                "90",
                "--fps",
                "1",
                "--frames",
                "1",
                "--cache-dir",
                str(render_cache),
                "--ffmpeg",
                str(ffmpeg),
            ],
            env=environment,
            capture_output=True,
            text=True,
            timeout=60,
        )
        return completed, output, (time.perf_counter() - started) * 1000

    def inspect(output: Path):
        digest = hashlib.sha256(output.read_bytes()).hexdigest()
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
        pixels = np.frombuffer(raw, dtype=np.uint8).reshape(90, 160, 3)
        return digest, [int(v) for v in pixels[40, 40]], [int(v) for v in pixels[40, 110]]

    cold, cold_output, cold_wall = render("cold-v1", online=True, refresh=False)
    if cold.returncode != 0:
        raise RuntimeError(f"cold remote script render failed: {cold.stderr}")
    cold_receipt = json.loads(cold.stdout)
    cold_hash, cold_classic, cold_module = inspect(cold_output)
    requests_after_cold = len(state["requests"])

    warm, warm_output, warm_wall = render("warm-v1-offline", online=False, refresh=False)
    if warm.returncode != 0:
        raise RuntimeError(f"offline remote script render failed: {warm.stderr}")
    warm_receipt = json.loads(warm.stdout)
    warm_hash, warm_classic, warm_module = inspect(warm_output)
    requests_after_warm = len(state["requests"])

    state["version"] = 2
    refreshed, refreshed_output, refreshed_wall = render(
        "refresh-v2", online=True, refresh=True
    )
    if refreshed.returncode != 0:
        raise RuntimeError(f"refresh remote scripts failed: {refreshed.stderr}")
    refreshed_receipt = json.loads(refreshed.stdout)
    refreshed_hash, refreshed_classic, refreshed_module = inspect(refreshed_output)
    offline_v2, offline_v2_output, offline_v2_wall = render(
        "warm-v2-offline", online=False, refresh=False
    )
    if offline_v2.returncode != 0:
        raise RuntimeError(f"offline v2 scripts failed: {offline_v2.stderr}")
    offline_v2_receipt = json.loads(offline_v2.stdout)
    offline_v2_hash, offline_v2_classic, offline_v2_module = inspect(offline_v2_output)

    disabled, disabled_output, _ = render(
        "disabled", online=True, refresh=False, configured=False
    )
    disabled_error = disabled.stderr.strip()
    disabled_closed = (
        inspect(disabled_output)[1:] if disabled.returncode == 0 else ([], [])
    )

    def near(pixel: list[int], expected: tuple[int, int, int]) -> bool:
        return all(abs(pixel[index] - expected[index]) < 8 for index in range(3))

    checks = {
        "all_three_remote_scripts_fetched": requests_after_cold == 3,
        "classic_executed_red": near(cold_classic, (220, 40, 40)),
        "remote_module_and_dependency_executed_green": near(cold_module, (20, 200, 70)),
        "offline_warm_succeeds": warm.returncode == 0,
        "offline_warm_no_server_requests": requests_after_warm == requests_after_cold,
        "offline_warm_artifact_hit": bool(warm_receipt["artifact_cache_hit"]),
        "offline_warm_hash_identical": warm_hash == cold_hash,
        "refresh_classic_blue": near(refreshed_classic, (40, 80, 220)),
        "refresh_module_dependency_orange": near(refreshed_module, (230, 140, 30)),
        "refresh_invalidates_artifact": not refreshed_receipt["artifact_cache_hit"],
        "refresh_changes_hash": refreshed_hash != cold_hash,
        "refreshed_offline_hit": bool(offline_v2_receipt["artifact_cache_hit"]),
        "refreshed_offline_hash_identical": offline_v2_hash == refreshed_hash,
        "default_policy_skips_remote_scripts": disabled.returncode == 0
        and near(disabled_closed[0], (17, 17, 17))
        and near(disabled_closed[1], (17, 17, 17)),
    }
    if not all(checks.values()):
        raise RuntimeError(
            f"remote script checks failed: {json.dumps(checks)}; pixels={cold_classic},{cold_module},{refreshed_classic},{refreshed_module}; requests={state['requests']}; disabled={disabled_error!r}"
        )

    server.shutdown()
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "schema": "renderweave.remote-script-cache-probe.v1",
        "cli": arguments.cli,
        "server_requests": state["requests"],
        "checks": checks,
        "runs": {
            "cold_v1": {
                "receipt": cold_receipt,
                "sha256": cold_hash,
                "classic_pixel": cold_classic,
                "module_pixel": cold_module,
                "external_wall_ms": cold_wall,
            },
            "warm_v1_offline": {
                "receipt": warm_receipt,
                "sha256": warm_hash,
                "classic_pixel": warm_classic,
                "module_pixel": warm_module,
                "external_wall_ms": warm_wall,
            },
            "refresh_v2": {
                "receipt": refreshed_receipt,
                "sha256": refreshed_hash,
                "classic_pixel": refreshed_classic,
                "module_pixel": refreshed_module,
                "external_wall_ms": refreshed_wall,
            },
            "warm_v2_offline": {
                "receipt": offline_v2_receipt,
                "sha256": offline_v2_hash,
                "classic_pixel": offline_v2_classic,
                "module_pixel": offline_v2_module,
                "external_wall_ms": offline_v2_wall,
            },
        },
        "disabled_run": {
            "returncode": disabled.returncode,
            "stderr": disabled_error,
            "pixels": list(disabled_closed),
        },
        "boundary": "Verified remote classic script plus remote ES module static relative import graph from pinned cache. Dynamic import, import attributes, bare packages, remote source maps, workers and streaming fetch are not claimed.",
    }
    result_path = (root / arguments.result).resolve()
    result_path.parent.mkdir(parents=True, exist_ok=True)
    result_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Measure decoded RGB differences by named region and uniform tile."""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import subprocess
from pathlib import Path

import numpy as np


def parse_arguments() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--ffmpeg", default="ffmpeg")
    parser.add_argument("--width", type=int, required=True)
    parser.add_argument("--height", type=int, required=True)
    parser.add_argument("--frames", type=int, required=True)
    parser.add_argument("--regions", type=Path)
    parser.add_argument("--tile-cols", type=int, default=8)
    parser.add_argument("--tile-rows", type=int, default=6)
    parser.add_argument("--top-tiles", type=int, default=16)
    parser.add_argument("--result", type=Path)
    return parser.parse_args()


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def decode(ffmpeg: str, path: Path, expected: int) -> np.ndarray:
    result = subprocess.run(
        [ffmpeg, "-v", "error", "-i", str(path), "-map", "0:v:0", "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if result.returncode != 0:
        raise SystemExit(f"FFmpeg RGB decode failed for {path}: {result.stderr.decode(errors='replace')}")
    if len(result.stdout) != expected:
        raise SystemExit(f"decoded byte count for {path} is {len(result.stdout)}, expected {expected}")
    return np.frombuffer(result.stdout, dtype=np.uint8)


def validate_box(box: dict, width: int, height: int, label: str) -> tuple[int, int, int, int]:
    try:
        values = tuple(int(box[key]) for key in ("x", "y", "width", "height"))
    except (KeyError, TypeError, ValueError) as error:
        raise SystemExit(f"invalid {label} box: {box}") from error
    x, y, box_width, box_height = values
    if x < 0 or y < 0 or box_width <= 0 or box_height <= 0 or x + box_width > width or y + box_height > height:
        raise SystemExit(f"{label} box lies outside {width}x{height}: {box}")
    return values


def accumulator(frame_count: int) -> dict:
    return {
        "sum_squared": 0,
        "sum_absolute": 0,
        "above_16": 0,
        "channels": 0,
        "maximum": 0,
        "frame_squared": np.zeros(frame_count, dtype=np.int64),
    }


def add_frame(target: dict, difference: np.ndarray, frame: int) -> None:
    squared = int(np.sum(np.square(difference, dtype=np.int64), dtype=np.int64))
    target["sum_squared"] += squared
    target["frame_squared"][frame] = squared
    target["sum_absolute"] += int(np.sum(difference, dtype=np.int64))
    target["above_16"] += int(np.count_nonzero(difference > 16))
    target["channels"] += difference.size
    target["maximum"] = max(target["maximum"], int(difference.max(initial=0)))


def summarize(target: dict, area: int, frame_count: int, total_squared: int | None = None) -> dict:
    mse = target["sum_squared"] / max(1, target["channels"])
    frame_psnr = []
    frame_channels = area * 3
    for squared in target["frame_squared"]:
        frame_mse = int(squared) / frame_channels
        frame_psnr.append(None if frame_mse == 0 else round(10 * math.log10(255 * 255 / frame_mse), 4))
    finite = [value for value in frame_psnr if value is not None]
    result = {
        "pixels": area,
        "channels": target["channels"],
        "psnr_db": None if mse == 0 else round(10 * math.log10(255 * 255 / mse), 4),
        "mean_absolute_channel_difference": round(target["sum_absolute"] / max(1, target["channels"]), 6),
        "channels_above_16_percent": round(100 * target["above_16"] / max(1, target["channels"]), 4),
        "channels_above_16": target["above_16"],
        "maximum_channel_difference": target["maximum"],
        "lowest_frame_psnr_db": min(finite) if finite else None,
    }
    if total_squared:
        result["share_of_total_squared_error_percent"] = round(100 * target["sum_squared"] / total_squared, 4)
    return result


def main() -> None:
    args = parse_arguments()
    if min(args.width, args.height, args.frames, args.tile_cols, args.tile_rows, args.top_tiles) <= 0:
        raise SystemExit("dimensions, frame count, tile counts and top-tiles must be positive")
    expected = args.width * args.height * 3 * args.frames
    reference = decode(args.ffmpeg, args.reference, expected).reshape(args.frames, args.height, args.width, 3)
    candidate = decode(args.ffmpeg, args.candidate, expected).reshape(args.frames, args.height, args.width, 3)

    named = []
    if args.regions:
        source = json.loads(args.regions.read_text(encoding="utf-8"))
        for index, item in enumerate(source["regions"]):
            name = str(item.get("name", f"region-{index}"))
            named.append({"name": name, "box": validate_box(item, args.width, args.height, name)})
    tiles = []
    for row in range(args.tile_rows):
        for column in range(args.tile_cols):
            x0, x1 = args.width * column // args.tile_cols, args.width * (column + 1) // args.tile_cols
            y0, y1 = args.height * row // args.tile_rows, args.height * (row + 1) // args.tile_rows
            tiles.append({
                "name": f"r{row + 1:02d}-c{column + 1:02d}",
                "box": (x0, y0, x1 - x0, y1 - y0),
            })

    whole = accumulator(args.frames)
    for item in named + tiles:
        item["accumulator"] = accumulator(args.frames)
    for frame in range(args.frames):
        difference = np.abs(reference[frame].astype(np.int16) - candidate[frame].astype(np.int16))
        add_frame(whole, difference, frame)
        for item in named + tiles:
            x, y, width, height = item["box"]
            add_frame(item["accumulator"], difference[y:y + height, x:x + width], frame)

    total_squared = whole["sum_squared"]
    report = {
        "schema": "renderweave.video-region-diff.v1",
        "reference": {"path": str(args.reference), "sha256": sha256(args.reference)},
        "candidate": {"path": str(args.candidate), "sha256": sha256(args.candidate)},
        "dimensions": {"width": args.width, "height": args.height, "frames": args.frames},
        "whole": summarize(whole, args.width * args.height, args.frames),
        "named_regions": [
            {
                "name": item["name"],
                "box": dict(zip(("x", "y", "width", "height"), item["box"])),
                **summarize(item["accumulator"], item["box"][2] * item["box"][3], args.frames),
            }
            for item in named
        ],
        "tile_grid": {"columns": args.tile_cols, "rows": args.tile_rows, "disjoint": True},
        "worst_tiles": [
            {
                "name": item["name"],
                "box": dict(zip(("x", "y", "width", "height"), item["box"])),
                **summarize(item["accumulator"], item["box"][2] * item["box"][3], args.frames, total_squared),
            }
            for item in sorted(
                tiles,
                key=lambda entry: summarize(entry["accumulator"], entry["box"][2] * entry["box"][3], args.frames)["psnr_db"]
                if summarize(entry["accumulator"], entry["box"][2] * entry["box"][3], args.frames)["psnr_db"] is not None else 999,
            )[:args.top_tiles]
        ],
    }
    encoded = json.dumps(report, indent=2) + "\n"
    if args.result:
        args.result.parent.mkdir(parents=True, exist_ok=True)
        args.result.write_text(encoded, encoding="utf-8")
    print(encoded, end="")


if __name__ == "__main__":
    main()

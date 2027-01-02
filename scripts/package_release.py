#!/usr/bin/env python3
"""Build a deterministic-layout RenderWeave binary distribution and checksums."""

from __future__ import annotations

import argparse
import gzip
import hashlib
import io
import json
import os
import platform as host_platform
import re
import stat
import tarfile
import tempfile
import zipfile
from datetime import datetime, timezone
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
PLATFORMS = {"windows", "linux", "macos"}
ARCHITECTURES = {"x86_64", "aarch64"}
VERSION = re.compile(r"^v?(\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?)$")
DOCUMENTS = (
    "INSTALL.md",
    "README.md",
    "LICENSE",
    "THIRD_PARTY_NOTICES.md",
    "docs/network.md",
    "docs/chrome-backend.md",
    "docs/release-policy.md",
)


def parse_arguments() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True, help="release version such as v0.1.0")
    parser.add_argument("--platform", choices=sorted(PLATFORMS), default=default_platform())
    parser.add_argument("--arch", choices=sorted(ARCHITECTURES), default=default_arch())
    parser.add_argument("--bin-dir", type=Path, default=ROOT / "target/release")
    parser.add_argument("--output-dir", type=Path, default=ROOT / "target/dist")
    parser.add_argument("--allow-cross-package", action="store_true", help="permit a label that does not match this host")
    return parser.parse_args()


def default_platform() -> str:
    name = host_platform.system().lower()
    return "macos" if name == "darwin" else name


def default_arch() -> str:
    machine = host_platform.machine().lower()
    return "x86_64" if machine in {"amd64", "x86_64"} else "aarch64"


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def copy_release_file(source: Path, destination: Path, executable: bool = False) -> None:
    if not source.is_file():
        raise SystemExit(f"required release input is missing: {source}")
    destination.parent.mkdir(parents=True, exist_ok=True)
    destination.write_bytes(source.read_bytes())
    mode = 0o755 if executable else 0o644
    destination.chmod(mode if os.name != "nt" else stat.S_IREAD | stat.S_IWRITE)


def add_tar_entry(archive: tarfile.TarFile, path: Path, relative: str) -> None:
    info = tarfile.TarInfo(relative)
    data = path.read_bytes()
    info.size = len(data)
    info.mtime = 0
    info.mode = 0o755 if path.stat().st_mode & stat.S_IXUSR else 0o644
    info.uid = 0
    info.gid = 0
    info.uname = ""
    info.gname = ""
    archive.addfile(info, fileobj=io.BytesIO(data))


def write_archive(stage: Path, archive_path: Path, platform_name: str) -> None:
    files = sorted(path for path in stage.rglob("*") if path.is_file())
    if platform_name == "windows":
        with zipfile.ZipFile(archive_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
            for path in files:
                relative = path.relative_to(stage.parent).as_posix()
                info = zipfile.ZipInfo(relative, date_time=(1980, 1, 1, 0, 0, 0))
                info.compress_type = zipfile.ZIP_DEFLATED
                info.external_attr = 0o100644 << 16
                archive.writestr(info, path.read_bytes(), compresslevel=9)
    else:
        with archive_path.open("wb") as output:
            with gzip.GzipFile(fileobj=output, filename="", mode="wb", compresslevel=9, mtime=0) as compressed:
                with tarfile.open(fileobj=compressed, mode="w", format=tarfile.PAX_FORMAT) as archive:
                    for path in files:
                        add_tar_entry(archive, path, path.relative_to(stage.parent).as_posix())


def main() -> None:
    arguments = parse_arguments()
    match = VERSION.fullmatch(arguments.version)
    if match is None:
        raise SystemExit(f"invalid release version: {arguments.version}")
    host = (default_platform(), default_arch())
    if not arguments.allow_cross_package and (arguments.platform, arguments.arch) != host:
        raise SystemExit(
            f"refusing to label a {host[0]} {host[1]} build as "
            f"{arguments.platform} {arguments.arch}; use a matching runner or --allow-cross-package"
        )
    version = match.group(1)
    bin_dir = arguments.bin_dir.resolve()
    output_dir = arguments.output_dir.resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    suffix = ".exe" if arguments.platform == "windows" else ""
    package_name = f"renderweave-v{version}-{arguments.platform}-{arguments.arch}"
    archive_path = output_dir / f"{package_name}.{'zip' if arguments.platform == 'windows' else 'tar.gz'}"
    checksum_path = archive_path.with_name(f"{archive_path.name}.sha256")

    with tempfile.TemporaryDirectory(prefix="renderweave-release-") as temporary:
        stage = Path(temporary) / package_name
        for binary in ("rweave", "rweave-mcp"):
            copy_release_file(bin_dir / f"{binary}{suffix}", stage / "bin" / f"{binary}{suffix}", executable=True)
        for document in DOCUMENTS:
            copy_release_file(ROOT / document, stage / document)
        copy_release_file(ROOT / "fixtures/html/poster.html", stage / "examples/poster.html")
        example_root = ROOT / "examples/web-importmap"
        for source in sorted(path for path in example_root.rglob("*") if path.is_file()):
            copy_release_file(source, stage / "examples/web-importmap" / source.relative_to(example_root))
        chrome_example = ROOT / "examples/chrome-backend"
        for source in sorted(path for path in chrome_example.rglob("*") if path.is_file()):
            copy_release_file(source, stage / "examples/chrome-backend" / source.relative_to(chrome_example))

        manifest_files = []
        for path in sorted(item for item in stage.rglob("*") if item.is_file()):
            relative = path.relative_to(stage).as_posix()
            manifest_files.append({"path": relative, "bytes": path.stat().st_size, "sha256": sha256(path)})
        manifest = {
            "schema": "renderweave.binary-manifest.v1",
            "version": arguments.version,
            "platform": arguments.platform,
            "architecture": arguments.arch,
            "files": manifest_files,
        }
        (stage / "release-manifest.json").write_bytes(
            f"{json.dumps(manifest, indent=2, sort_keys=True)}\n".encode()
        )
        write_archive(stage, archive_path, arguments.platform)

    checksum = sha256(archive_path)
    checksum_path.write_bytes(f"{checksum}  {archive_path.name}\n".encode("ascii"))
    print(json.dumps({
        "archive": str(archive_path),
        "bytes": archive_path.stat().st_size,
        "sha256": checksum,
        "manifest_version": arguments.version,
        "packaged_at_utc": datetime.now(timezone.utc).isoformat(),
    }, sort_keys=True))


if __name__ == "__main__":
    main()

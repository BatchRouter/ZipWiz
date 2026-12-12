"""Verify the shipped CLI can read every public wire fixture, independent of local encoding."""

import argparse
import hashlib
import os
from pathlib import Path
import stat
import subprocess
import tempfile


METADATA = {
    # Relative name: (kind, Unix mode, UTC seconds from 1970, fractional nanoseconds)
    "sample": ("directory", 0o750, 1704067200, 0),
    "sample/empty-dir": ("directory", 0o751, 1704067440, 0),
    "sample/empty.txt": ("file", 0o644, 1704067500, 0),
    "sample/hello.txt": ("file", 0o755, 1704067260, 123456700),
    "sample/nested": ("directory", 0o711, 1704067320, 0),
    "sample/nested/café.txt": ("file", 0o640, 1704067380, 0),
    "sample/second-hello.txt": ("file", 0o600, 1704067560, 0),
}


def files(root):
    return {entry.relative_to(root).as_posix(): entry.read_bytes()
            for entry in root.rglob("*") if entry.is_file()}


def verify_metadata(root):
    entries = {entry.relative_to(root).as_posix(): entry for entry in root.rglob("*")}
    if entries.keys() != METADATA.keys():
        raise ValueError("restored paths differ for metadata.zwz")
    for name, (kind, mode, seconds, nanos) in METADATA.items():
        info = entries[name].lstat()
        valid_kind = stat.S_ISDIR if kind == "directory" else stat.S_ISREG
        if not valid_kind(info.st_mode):
            raise ValueError(f"restored entry type differs for {name}")
        if info.st_mtime_ns != seconds * 1_000_000_000 + nanos:
            raise ValueError(f"restored modification time differs for {name}: {info.st_mtime_ns}")
        if os.name == "posix" and stat.S_IMODE(info.st_mode) != mode:
            raise ValueError(f"restored mode differs for {name}: {stat.S_IMODE(info.st_mode):04o}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", required=True, type=Path)
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    fixtures = Path(__file__).resolve().parents[1] / "fixtures"
    expected = {"sample/" + key: contents for key, contents in files(fixtures / "sample").items()}
    # Git's text checkout settings can change line endings in the working tree.
    expected = {key: data.replace(b"\r\n", b"\n") for key, data in expected.items()}
    metadata_files = {
        **expected,
        "sample/empty.txt": b"",
        "sample/second-hello.txt": expected["sample/hello.txt"],
    }
    sums = {}
    for line in (fixtures / "SHA256SUMS").read_text(encoding="utf-8").splitlines():
        digest, name = line.split()
        sums[name] = digest
    names = {"quick.zwz", "standard.zwz", "maximum.zwz", "metadata.zwz"}
    if set(sums) != names:
        raise ValueError("the public manifest must contain the three classic fixtures and the metadata fixture")
    with tempfile.TemporaryDirectory(prefix="zipwiz-reader-") as work:
        for name in sorted(names):
            archive = fixtures / name
            if hashlib.sha256(archive.read_bytes()).hexdigest() != sums[name]:
                raise ValueError(f"fixture digest mismatch for {name}")
            output = Path(work) / archive.stem
            subprocess.run([cli, "test", archive], check=True)
            subprocess.run([cli, "extract", archive, output], check=True)
            if files(output) != (metadata_files if name == "metadata.zwz" else expected):
                raise ValueError(f"restored filenames or bytes differ for {name}")
            if name == "metadata.zwz":
                verify_metadata(output)
    print("All four reference archives restored their expected files. The metadata fixture retained its timestamps and supported modes.")


if __name__ == "__main__":
    main()

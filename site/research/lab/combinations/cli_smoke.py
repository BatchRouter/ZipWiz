"""Verify that every registered recipe works through separate create/extract CLI processes."""

import argparse
import csv
import hashlib
from pathlib import Path
import shutil
import subprocess
import tempfile


def files(root):
    return {f.relative_to(root).as_posix(): hashlib.sha256(f.read_bytes()).hexdigest()
            for f in root.rglob("*") if f.is_file()}


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--lab", required=True, type=Path)
parser.add_argument("--ripgrep", required=True, type=Path)
parser.add_argument("--out", required=True, type=Path)
args = parser.parse_args()
configs = subprocess.check_output([args.lab, "--list-configs"], text=True).splitlines()
if len(set(configs)) != 80:
    raise ValueError("the frozen roster contains 80 configurations")
with tempfile.TemporaryDirectory(prefix="zipwiz-cli-smoke-") as tmp:
    root = Path(tmp) / "input"
    root.mkdir()
    members = sorted(p for p in args.ripgrep.rglob("*") if p.is_file() and p.suffix == ".rs")
    for path in members[:12]:
        target = root / path.relative_to(args.ripgrep)
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, target)
    if len(files(root)) != 12:
        raise ValueError("this smoke requires twelve public Rust source files")
    (root / "empty").touch()
    (root / "café.txt").write_bytes("ZipWiz ↔ Rust".encode("utf-8"))
    expected = files(root)
    with args.out.open("x", encoding="utf-8", newline="") as out:
        writer = csv.writer(out)
        writer.writerow(["config", "members", "archive_bytes", "archive_sha256", "verified"])
        for config in configs:
            with tempfile.TemporaryDirectory(dir=tmp) as run:
                archive = Path(run) / "packed.zwlab"
                restored = Path(run) / "output"
                subprocess.run([args.lab, "create", config, root, archive], check=True,
                               stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
                subprocess.run([args.lab, "extract", archive, restored], check=True,
                               stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
                if files(restored) != expected:
                    raise ValueError(f"{config} changed the restored tree")
                writer.writerow([config, len(expected), archive.stat().st_size,
                                 hashlib.sha256(archive.read_bytes()).hexdigest(), 1])
print(f"{len(configs)} separate-process CLI round trips passed")

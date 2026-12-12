"""Time complete archive workflows using installed tools and the experimental Rust CLI."""

import argparse
import csv
import hashlib
import json
import os
from pathlib import Path
import platform
import random
import shutil
import subprocess
import tempfile
import time

import psutil


def file_hash(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def tree(root):
    return {path.relative_to(root).as_posix(): (path.stat().st_size, file_hash(path))
            for path in root.rglob("*") if path.is_file()}


def commands(method, args, source, archive, restored):
    if method.startswith("openzl/"):
        profile = method.split("/", 1)[1]
        member, = [f for f in source.rglob("*") if f.is_file()]
        output = restored / member.relative_to(source)
        output.parent.mkdir(exist_ok=True, parents=True)
        return ([args.openzl, "compress", member, "--profile", profile, "-o", archive],
                [args.openzl, "decompress", archive, "-o", output])
    if method.startswith("lab/"):
        config = method.split("/", 1)[1]
        return ([args.lab, "create", config, source, archive],
                [args.lab, "extract", archive, restored])
    if method.startswith("7z-"):
        level = method.rsplit("-", 1)[1]
        return ([args.sevenzip, "a", "-t7z", "-m0=LZMA2", "-mx=" + level,
                 "-mmt=1", "-ms=on", "-bd", "-bb0", archive, "."],
                [args.sevenzip, "x", "-bd", "-bb0", "-o" + str(restored), archive])
    recipes = {
        "zip-store": ["--format=zip", "--options", "zip:compression=store"],
        "zip-deflate6": ["--format=zip", "--options", "zip:compression-level=6"],
        "tar.gz-6": ["--format=ustar", "-z", "--options", "gzip:compression-level=6,gzip:!timestamp"],
        "tar.zst-3": ["--format=ustar", "--zstd", "--options", "zstd:compression-level=3"],
        "tar.zst-9": ["--format=ustar", "--zstd", "--options", "zstd:compression-level=9"],
        "tar.lz4-1": ["--format=ustar", "--lz4", "--options", "lz4:compression-level=1"],
        "tar.xz-3": ["--format=ustar", "-J", "--options", "xz:compression-level=3"],
    }
    return ([args.tar, "-cf", archive, *recipes[method], "."],
            [args.tar, "-xf", archive, "-C", restored])


def timed(argv, cwd):
    start = time.perf_counter_ns()
    subprocess.run(argv, cwd=cwd, check=True, stdout=subprocess.DEVNULL,
                   stderr=subprocess.PIPE, timeout=300)
    return time.perf_counter_ns() - start


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--lab", type=Path, required=True)
    parser.add_argument("--sevenzip", type=Path, required=True)
    parser.add_argument("--openzl", type=Path, help="Optional official CPU single-file comparator")
    parser.add_argument("--lz4", type=Path, help="External LZ4 CLI for bsdtar builds without bundled LZ4")
    parser.add_argument("--tar", type=Path, default=shutil.which("tar"))
    parser.add_argument("--core", type=int, required=True)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--seed", type=int, default=72061)
    parser.add_argument("--methods", default="zip-store,zip-deflate6,tar.gz-6,tar.zst-3,tar.zst-9,7z-lzma2-1,7z-lzma2-5,lab/path-solid-zstd3")
    parser.add_argument("--cases")
    parser.add_argument("--picks", type=Path, help="Additional lab configs, as JSON case name to IDs")
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("--rounds must be positive")
    for field in ("root", "out", "lab", "tar", "sevenzip"):
        setattr(args, field, Path(getattr(args, field)).resolve())
    keep = set(args.cases.split(",")) if args.cases else None
    sources = {p.name: p for p in sorted(args.root.iterdir()) if p.is_dir() and (keep is None or p.name in keep)}
    if not sources or (keep and set(sources) != keep):
        parser.error("the requested fixtures must exist")
    picks = json.loads(args.picks.read_text()) if args.picks else {}
    manifests = {name: tree(source) for name, source in sources.items()}
    base = args.methods.split(",")
    methods = {name: list(dict.fromkeys(base + ["lab/" + c for c in picks.get(name, [])]))
               for name in sources}
    if args.openzl:
        args.openzl = args.openzl.resolve()
        for name, entries in manifests.items():
            if len(entries) == 1:
                methods[name].append("openzl/serial")
                if "sao" in name:
                    methods[name].append("openzl/sao")
                if "numeric" in name:
                    methods[name].append("openzl/le-u32")
                if name == "dwd-hamburg":
                    methods[name].append("openzl/le-i32")
    if args.lz4:
        args.lz4 = args.lz4.resolve(strict=True)
        os.environ["PATH"] = str(args.lz4.parent) + os.pathsep + os.environ.get("PATH", "")
    process = psutil.Process()
    affinity = process.cpu_affinity()
    process.cpu_affinity([args.core])
    rng = random.Random(args.seed)
    columns = ["phase", "round", "position", "case", "method", "files", "input_bytes",
               "archive_bytes", "pack_ns", "restore_ns", "archive_sha256", "verified"]
    try:
        with args.out.open("x", encoding="utf-8", newline="") as sink:
            writer = csv.DictWriter(sink, fieldnames=columns)
            writer.writeheader()
            with tempfile.TemporaryDirectory(prefix="zipwiz-rivals-") as scratch:
                root = Path(scratch)
                for rep in range(args.rounds + 1):
                    operations = [(name, method) for name in sources for method in methods[name]]
                    rng.shuffle(operations)
                    for position, (name, method) in enumerate(operations):
                        with tempfile.TemporaryDirectory(dir=root) as work:
                            archive = Path(work) / "sample.archive"
                            restored = Path(work) / "restored"
                            if not method.startswith("lab/"):
                                restored.mkdir()
                            create, extract = commands(method, args, sources[name], archive, restored)
                            pack_ns = timed(create, sources[name])
                            restore_ns = timed(extract, sources[name])
                            if tree(restored) != manifests[name]:
                                raise ValueError(f"{name}/{method} restored tree mismatch")
                            writer.writerow(dict(zip(columns, [
                                "warmup" if rep == 0 else "measure", rep, position + 1, name,
                                method, len(manifests[name]), sum(n for n, _ in manifests[name].values()),
                                archive.stat().st_size, pack_ns, restore_ns, file_hash(archive), 1])))
                            sink.flush()
    finally:
        process.cpu_affinity(affinity)
    metadata = {
        "os": platform.platform(), "python": platform.python_version(),
        "psutil": psutil.__version__, "affinity_logical_cpu": args.core,
        "rounds": args.rounds, "warmups": 1, "seed": args.seed, "methods": methods,
        "exe_sha256": {k: file_hash(v) for k, v in
                       {"libarchive_cli": args.tar, "7za": args.sevenzip, "lab": args.lab}.items()},
    }
    if args.openzl:
        metadata["exe_sha256"]["openzl"] = file_hash(args.openzl)
    if args.lz4:
        metadata["exe_sha256"]["external_lz4"] = file_hash(args.lz4)
    args.out.with_suffix(".json").write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()

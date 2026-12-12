"""Verify and time stock Windows x64 compression CLI profiles on fixed streams."""

import argparse
import csv
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import platform
import random
import shutil
import statistics
import struct
import subprocess
import tarfile
import tempfile
import time
import zipfile

import psutil


@dataclass(frozen=True)
class Asset:
    tool: str
    release: str
    zip_name: str
    sha256: str

    @property
    def url(self):
        return f"https://github.com/{self.release}/{self.zip_name}"


ASSETS = (
    Asset("zstd", "meta/zstd/releases/download/v1.6.0", "zstd-v1.6.0-win64.zip",
          "d1b4337932739f4dca65c9e98517d1dc6724d6f378dfff2ebb0ead81b9e6d4f2"),
    Asset("lz4", "lz4/lz4/releases/download/v1.11.1", "lz4_win64_v1_11_1.zip",
          "60eb63e00f83fc9613f16cc05cb198f91b41acf903e9092e98b4a7de9ac9783b"),
    Asset("brotli", "google/brotli/releases/download/v1.2.1", "brotli-x64-windows-static.zip",
          "9556acc3223662402cbc5b1a3fa3c4328badf231a7ed1be7128fc6750207188e"),
)
TAR_MTIME = 1577836800
TAR_MODE = 0o644
RAW_FIELDS = (
    "case", "profile", "tool", "phase", "round", "position", "input_bytes",
    "stream_bytes", "encoded_bytes", "encode_ms", "decode_ms", "input_sha256",
    "stream_sha256", "encoded_sha256", "verified", "status", "error",
    "encode_args", "decode_args",
)
SUMMARY_FIELDS = (
    "case", "profile", "tool", "input_bytes", "stream_bytes", "encoded_bytes",
    "encode_ms", "decode_ms", "encode_mib_s", "decode_mib_s", "successful_rounds",
    "measured_rounds", "status",
)


@dataclass(frozen=True)
class Profile:
    id: str
    tool: str
    encode_args: tuple[str, ...]
    decode_args: tuple[str, ...]


def profiles():
    for label, flags in (
        ("fast1", ("--fast=1",)), ("fast4", ("--fast=4",)),
        ("1", ("-1",)), ("3", ("-3",)), ("6", ("-6",)),
        ("9", ("-9",)), ("15", ("-15",)), ("3-long27", ("-3", "--long=27")),
    ):
        yield Profile(f"zstd-{label}", "zstd",
                      ("-q", "-k", "--single-thread", *flags, "{input}", "-o", "{output}"),
                      ("-q", "-k", "-d", "--single-thread", "-M256MiB", "{input}", "-o", "{output}"))
    yield Profile("zstd-1-t1", "zstd",
                  ("-q", "-k", "-1", "-T1", "{input}", "-o", "{output}"),
                  ("-q", "-k", "-d", "--single-thread", "-M256MiB", "{input}", "-o", "{output}"))
    for label, flags in (
        ("fast4", ("--fast=4",)), ("1", ("-1",)), ("hc3", ("-3",)),
        ("hc9", ("-9",)), ("hc12", ("-12",)), ("1-linked", ("-1", "-BD")),
    ):
        yield Profile(f"lz4-{label}", "lz4",
                      ("-q", "-k", "-z", "--single-thread", *flags, "{input}", "{output}"),
                      ("-q", "-k", "-d", "--single-thread", "{input}", "{output}"))
    for level in (0, 1, 4, 6, 9):
        yield Profile(f"brotli-{level}", "brotli",
                      ("-k", "-n", "-q", str(level), "-o", "{output}", "{input}"),
                      ("-k", "-n", "-d", "-o", "{output}", "{input}"))


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def write_json(path, value):
    with path.open("x", encoding="utf-8") as output:
        json.dump(value, output, ensure_ascii=False, indent=2)
        output.write("\n")


def extract_tools(asset_dir, workspace, env):
    executables = {}
    metadata = {}
    for asset in ASSETS:
        path = asset_dir / asset.zip_name
        if sha256(path) != asset.sha256:
            raise ValueError(f"{asset.zip_name} differs from its upstream release SHA-256")
        executable = workspace / f"{asset.tool}.exe"
        with zipfile.ZipFile(path) as archive:
            member, = [name for name in archive.namelist()
                       if PurePosixPath(name).name == executable.name]
            with archive.open(member) as source, executable.open("xb") as target:
                shutil.copyfileobj(source, target)
        version = subprocess.run(
            [executable, "--version"], env=env, cwd=workspace, check=True,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=10,
        ).stdout.decode("utf-8", errors="replace").strip()
        executables[asset.tool] = executable
        metadata[asset.tool] = {
            "asset_url": asset.url, "asset_sha256": asset.sha256,
            "binary_member": member, "binary_sha256": sha256(executable), "version": version,
        }
    return executables, metadata


def verify_tree(root, expected):
    files = []
    for path in root.rglob("*"):
        if path.is_symlink() or path.is_junction():
            raise ValueError(f"unsupported linked fixture path {path}")
        if path.is_file():
            files.append(path.relative_to(root).as_posix())
    files.sort(key=lambda name: name.encode("utf-8"))
    if files != [item["path"] for item in expected["files"]]:
        raise ValueError(f"{root.name} member paths differ from the manifest")
    tree_hash = hashlib.sha256()
    total = 0
    for item in expected["files"]:
        name = item["path"]
        path = root / name
        size = path.stat().st_size
        path_bytes = name.encode("utf-8")
        tree_hash.update(struct.pack("<I", len(path_bytes)))
        tree_hash.update(path_bytes)
        tree_hash.update(struct.pack("<Q", size))
        file_hash = hashlib.sha256()
        with path.open("rb") as stream:
            for block in iter(lambda: stream.read(1024 * 1024), b""):
                file_hash.update(block)
                tree_hash.update(block)
        if size != item["bytes"] or file_hash.hexdigest() != item["sha256"]:
            raise ValueError(f"{root.name}/{name} differs from the manifest")
        total += size
    if (total != expected["raw_bytes"] or len(files) != expected["file_count"]
            or tree_hash.hexdigest() != expected["path_order_tree_sha256"]):
        raise ValueError(f"{root.name} tree identity differs from the manifest")


def tar_fixture(root, expected, target):
    with tarfile.open(target, "x", format=tarfile.PAX_FORMAT, encoding="utf-8") as output:
        for item in expected["files"]:
            header = tarfile.TarInfo(item["path"])
            header.size = item["bytes"]
            header.uid = header.gid = 0
            header.uname = header.gname = ""
            header.mode = TAR_MODE
            header.mtime = TAR_MTIME
            with (root / item["path"]).open("rb") as source:
                output.addfile(header, source)

    with tarfile.open(target, "r:", encoding="utf-8") as archive:
        members = archive.getmembers()
        if len(members) != len(expected["files"]):
            raise ValueError(f"{root.name} TAR has the wrong number of members")
        for member, item in zip(members, expected["files"], strict=True):
            if (not member.isfile() or member.name != item["path"] or member.size != item["bytes"]
                    or member.uid or member.gid or member.uname or member.gname
                    or member.mode != TAR_MODE or member.mtime != TAR_MTIME):
                raise ValueError(f"{root.name} TAR metadata differs at {item['path']}")
            with archive.extractfile(member) as extracted:
                if hashlib.file_digest(extracted, "sha256").hexdigest() != item["sha256"]:
                    raise ValueError(f"{root.name} TAR content differs at {item['path']}")


def prepare_fixtures(sources, workspace):
    paths = {}
    metadata = {}
    for root, manifest in sources:
        root = Path(root).resolve(strict=True)
        manifest = Path(manifest).resolve(strict=True)
        manifest_bytes = manifest.read_bytes()
        for expected in json.loads(manifest_bytes)["cases"]:
            case = expected["name"]
            if not case or Path(case).name != case or case in {".", ".."} or case in paths:
                raise ValueError(f"invalid or duplicate case name {case!r}")
            directory = root / case
            verify_tree(directory, expected)
            if expected["file_count"] == 1:
                item, = expected["files"]
                stream = directory / item["path"]
                fmt = "raw"
                stream_hash = item["sha256"]
            else:
                stream = workspace / f"{case}.tar"
                tar_fixture(directory, expected, stream)
                fmt = "pax-tar"
                stream_hash = sha256(stream)
            paths[case] = stream
            metadata[case] = {
                "format": fmt, "file_count": expected["file_count"],
                "input_bytes": expected["raw_bytes"],
                "input_sha256": expected["path_order_tree_sha256"],
                "stream_bytes": stream.stat().st_size, "stream_sha256": stream_hash,
                "manifest_name": manifest.name,
                "manifest_sha256": hashlib.sha256(manifest_bytes).hexdigest(),
            }
    if not paths:
        raise ValueError("no fixtures found")
    return paths, metadata


def time_command(executable, template, source, target, env, timeout):
    command = [executable, *(arg.format(input=source, output=target) for arg in template)]
    start = time.perf_counter_ns()
    try:
        completed = subprocess.run(command, cwd=target.parent, env=env, stdout=subprocess.DEVNULL,
                                   stderr=subprocess.PIPE, timeout=timeout)
    except subprocess.TimeoutExpired:
        return (time.perf_counter_ns() - start) / 1e6, "timeout", f"exceeded {timeout}s cap"
    elapsed = (time.perf_counter_ns() - start) / 1e6
    if completed.returncode:
        diagnostic = completed.stderr.decode("utf-8", errors="replace").strip()
        for path, replacement in ((source, "{input}"), (target, "{output}"),
                                  (executable, executable.name), (target.parent, "{workspace}")):
            diagnostic = diagnostic.replace(str(path), replacement)
        diagnostic = diagnostic[-1000:]
        return elapsed, "error", f"exit {completed.returncode}: {diagnostic}"
    if not target.is_file():
        return elapsed, "error", "output file missing"
    return elapsed, "ok", ""


def measure(source, case, profile, executable, workspace, env, timeout):
    result = {"verified": 0}
    encoded = workspace / "encoded.bin"
    restored = workspace / "restored.bin"
    try:
        elapsed, status, error = time_command(executable, profile.encode_args, source, encoded,
                                              env, timeout)
        result.update(encode_ms=elapsed)
        if status != "ok":
            result.update(status="encode-" + status, error=error)
            return result
        result.update(encoded_bytes=encoded.stat().st_size, encoded_sha256=sha256(encoded))
        elapsed, status, error = time_command(executable, profile.decode_args, encoded, restored,
                                              env, timeout)
        result.update(decode_ms=elapsed)
        if status != "ok":
            result.update(status="decode-" + status, error=error)
        elif restored.stat().st_size != case["stream_bytes"] or sha256(restored) != case["stream_sha256"]:
            result.update(status="verify-error", error="decoded stream length or SHA-256 mismatch")
        else:
            result.update(verified=1, status="ok")
        return result
    finally:
        encoded.unlink(missing_ok=True)
        restored.unlink(missing_ok=True)


def write_summary(path, measured):
    with path.open("x", encoding="utf-8", newline="") as output:
        writer = csv.DictWriter(output, fieldnames=SUMMARY_FIELDS)
        writer.writeheader()
        for rows in measured.values():
            success = [row for row in rows if row["status"] == "ok" and row["verified"]]
            base = {field: rows[0][field]
                    for field in ("case", "profile", "tool", "input_bytes", "stream_bytes")}
            base.update(successful_rounds=len(success), measured_rounds=len(rows))
            if len(success) != len(rows):
                writer.writerow(dict(base, status="incomplete"))
                continue
            size = statistics.median(row["encoded_bytes"] for row in success)
            encode = statistics.median(row["encode_ms"] for row in success)
            decode = statistics.median(row["decode_ms"] for row in success)
            mib = base["input_bytes"] / (1024 * 1024)
            writer.writerow(
                dict(base, encoded_bytes=size, encode_ms=encode, decode_ms=decode,
                     encode_mib_s=mib * 1000 / encode, decode_mib_s=mib * 1000 / decode, status="ok")
            )


def run(args, output):
    process = psutil.Process()
    original = process.cpu_affinity()
    if args.core not in original:
        raise SystemExit(f"logical CPU {args.core} is outside this process's affinity")
    process.cpu_affinity([args.core])
    env = {key: value for key, value in os.environ.items()
           if not key.upper().startswith(("ZSTD_", "LZ4_", "BROTLI_"))}
    label = args.asset_dir.resolve(strict=True)
    try:
        with tempfile.TemporaryDirectory(prefix="zipwiz-stock-run-") as workdir:
            workspace = Path(workdir)
            executables, tools = extract_tools(label, workspace, env)
            inputs, cases = prepare_fixtures(args.fixtures, workspace)
            all_profiles = list(profiles())
            print(f"{len(cases)} verified fixtures, {len(all_profiles)} native profiles", flush=True)
            write_json(output["inputs"], {
                "cases": cases,
                "tar": {"format": "pax", "encoding": "utf-8", "mtime": TAR_MTIME,
                        "uid": 0, "gid": 0, "mode_octal": format(TAR_MODE, "04o"),
                        "directory_headers": False},
            })
            write_json(output["host"], {
                "platform": platform.platform(), "architecture": platform.machine(),
                "processor": platform.processor(), "python": platform.python_version(),
                "psutil": psutil.__version__, "affinity_logical_cpu": args.core,
                "logical_cores": psutil.cpu_count(), "physical_cores": psutil.cpu_count(logical=False),
                "seed": args.seed, "rounds": args.rounds, "warmups": args.warmups,
                "timeout_seconds": args.timeout, "tools": tools,
                "profiles": [vars(profile) for profile in all_profiles],
            })
            rng = random.Random(args.seed)
            measured = {(name, profile.id): [] for name in sorted(cases) for profile in all_profiles}
            failures = 0
            count = 0
            with output["raw"].open("x", encoding="utf-8", newline="") as sink:
                writer = csv.DictWriter(sink, fieldnames=RAW_FIELDS)
                writer.writeheader()
                for phase, rounds in (("warmup", range(1 - args.warmups, 1)),
                                      ("measured", range(1, args.rounds + 1))):
                    for repetition in rounds:
                        jobs = [(name, profile) for name in sorted(cases) for profile in all_profiles]
                        rng.shuffle(jobs)
                        for position, (name, profile) in enumerate(jobs, 1):
                            case = cases[name]
                            metrics = measure(inputs[name], case, profile, executables[profile.tool],
                                              workspace, env, args.timeout)
                            row = {"case": name, "profile": profile.id, "tool": profile.tool,
                                   "phase": phase, "round": repetition, "position": position,
                                   **{key: case[key] for key in ("input_bytes", "stream_bytes",
                                                               "input_sha256", "stream_sha256")},
                                   "encode_args": json.dumps(profile.encode_args),
                                   "decode_args": json.dumps(profile.decode_args), **metrics}
                            writer.writerow(row)
                            sink.flush()
                            if phase == "measured":
                                measured[name, profile.id].append(row)
                            failures += not row["verified"]
                            count += 1
                            if count % 50 == 0:
                                print(f"{count} trials, {failures} failures", flush=True)
                        print(f"{phase} round {repetition} complete", flush=True)
            write_summary(output["summary"], measured)
            print(f"{count} trials finished, {failures} failures", flush=True)
    finally:
        process.cpu_affinity(original)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--asset-dir", type=Path, required=True, help="directory with the three official ZIPs")
    parser.add_argument("--fixtures", action="append", nargs=2, metavar=("ROOT", "MANIFEST"), required=True)
    parser.add_argument("--output", type=Path, required=True, help="output filename prefix")
    parser.add_argument("--core", type=int, default=2)
    parser.add_argument("--seed", type=int, default=69109)
    parser.add_argument("--warmups", type=int, default=1)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--timeout", type=int, default=45, help="seconds per native subprocess")
    args = parser.parse_args()
    if args.warmups < 0 or args.rounds < 1 or args.timeout < 1:
        parser.error("require positive rounds and timeout, and nonnegative warmups")
    output = {key: Path(str(args.output) + suffix) for key, suffix in
              (("raw", ".csv"), ("summary", "-summary.csv"), ("host", "-host.json"),
               ("inputs", "-inputs.json"))}
    if any(path.exists() for path in output.values()):
        parser.error("output already exists, choose a new prefix")
    run(args, output)


if __name__ == "__main__":
    main()

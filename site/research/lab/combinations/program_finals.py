"""Run matched Windows archive workflows using native console programs only."""

import argparse
import csv
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import platform
import random
import subprocess
import tempfile
from time import perf_counter_ns

import psutil

from desktop_profiles import FIELDS, MAGIC, PROFILES as DESKTOP, command, load_cases, summarize, verify_tools
from rar_profiles import PACKAGES, RAR_CREATE, RAR_EXTRACT
from rivals import file_hash, tree


CASES = ("ripgrep", "silesia-dickens", "dwd-hamburg")
SEED = 72326106
TIMEOUT = 180
TAR_SHA256 = "a3ac62fd4cdf619a7c53f71ca3fe5fb42f72020975670ff29afe3603f6416a8e"


def rar_profile(*options):
    return ("rar", "rar", ("a", *RAR_CREATE, *options, "{archive}", "*"),
            ("x", *RAR_EXTRACT, "{archive}", "{restored_dir}"), "source")


def tar_profile(level):
    return ("tar", "tar.zst", ("-cf", "{archive}", "--format=ustar", "--zstd", "--options",
                                f"zstd:compression-level={level}", "."),
            ("-xf", "{archive}", "-C", "{restored}"), "source")


PROFILES = {
    "7z-zip-deflate-5": DESKTOP["7z-zip-deflate-5"],
    "7z-lzma2-5-solid": ("sevenzip", *DESKTOP["nanazip-7z-lzma2-5-solid"][1:]),
    "rar5-normal": rar_profile("-m3"),
    "rar5-solid-best": rar_profile("-m5", "-s", "-md32m"),
    "nanazip-zip-deflate5": DESKTOP["nanazip-zip-deflate5"],
    "nanazip-7z-lzma2-5-solid": DESKTOP["nanazip-7z-lzma2-5-solid"],
    "bandizip8-zip-deflate5": DESKTOP["bandizip8-zip-deflate5"],
    "bandizip8-7z-lzma2-5": ("bandizip", "7z", ("c", "-y", "-l:5", "-t:1", "{archive}", "{members}"),
                              ("x", "-y", "-o:{restored}", "{archive}"), "source"),
    "windows-bsdtar-zstd3": tar_profile(3),
    "windows-bsdtar-zstd9": tar_profile(9),
    "lab/path-solid-zstd3": DESKTOP["lab/path-solid-zstd3"],
    "lab/path-solid-zstd8": ("lab", "zwl", ("create", "path-solid-zstd8", "{source}", "{archive}"),
                             ("extract", "{archive}", "{restored}"), "source"),
    "temurin-jar-deflate": DESKTOP["temurin-jar-deflate"],
}
FORMAT_MAGIC = {**MAGIC, "rar": b"Rar!\x1a\x07\x01\x00", "tar.zst": b"\x28\xb5\x2f\xfd"}


def check_tools(args):
    desktop = {name: profile for name, profile in PROFILES.items() if profile[0] not in ("rar", "tar")}
    paths, metadata = verify_tools(args, desktop)
    rar, tar = args.rar.resolve(strict=True), args.tar.resolve(strict=True)
    rar_hash = file_hash(rar)
    package_hash = file_hash(args.rar_package)
    license_hash = file_hash(rar.with_name("License.txt"))
    if (rar_hash, package_hash, license_hash) != tuple(
        PACKAGES[key] for key in ("rar_sha256", "installer_sha256", "license_sha256")
    ):
        raise ValueError("RAR console, package, or licence differs from the signed trial lane")
    if file_hash(tar) != TAR_SHA256:
        raise ValueError("Windows tar executable differs from the archive lane pin")
    probe = {"creationflags": subprocess.CREATE_NO_WINDOW, "capture_output": True, "timeout": 15}
    banner = subprocess.run([rar, "-?"], cwd=rar.parent, **probe).stdout.decode(errors="replace")
    if "RAR 7.23 x64" not in banner or "Trial version" not in banner or "expired" in banner.lower():
        raise ValueError("expected a working vendor RAR 7.23 trial console")
    tar_version = subprocess.run([tar, "--version"], check=True, **probe).stdout.decode().strip()
    metadata["rar"] = {"program": "WinRAR", "version": "RAR 7.23 x64 trial", "executable": rar.name,
                       "executable_sha256": rar_hash, "package_sha256": package_hash, "license_sha256": license_hash,
                       "package_url": "https://www.rarlab.com/rar/winrar-x64-723.exe",
                       "signature": "Vendor package and console confirmed Valid, win.rar GmbH, in the earlier signed trial lane"}
    metadata["tar"] = {"program": "Windows bsdtar", "version": tar_version, "executable": tar.name,
                       "executable_sha256": TAR_SHA256}
    return {**paths, "rar": rar, "tar": tar}, metadata


def timed(stage, argv, cwd):
    executable = Path(argv[0]).name
    now = perf_counter_ns()
    try:
        result = subprocess.run(argv, cwd=cwd, stdin=subprocess.DEVNULL, capture_output=True,
                                timeout=TIMEOUT, creationflags=subprocess.CREATE_NO_WINDOW)
    except subprocess.TimeoutExpired:
        raise RuntimeError(f"{stage}: {executable} timed out after {TIMEOUT} seconds") from None
    except OSError as error:
        raise RuntimeError(f"{stage}: could not start {executable} (OS error {error.errno})") from None
    elapsed = perf_counter_ns() - now
    if result.returncode:
        raise RuntimeError(f"{stage}: {executable} exited with code {result.returncode}")
    return elapsed


def measure(profile, executable, source, expected, scratch):
    tool, fmt, pack, restore, restore_cwd = profile
    with tempfile.TemporaryDirectory(prefix="program-finals-", dir=scratch) as area:
        work = Path(area)
        archive, restored = work / f"archive.{fmt}", work / "restored"
        if tool != "lab":
            restored.mkdir()
        paths = {"source": str(source), "archive": str(archive), "restored": str(restored),
                 "restored_dir": str(restored) + os.sep}
        pack_ns = timed("pack", command(pack, executable, source, paths), source)
        if not archive.is_file():
            raise ValueError(f"pack: missing expected {fmt} archive")
        with archive.open("rb") as stream:
            magic = FORMAT_MAGIC[fmt]
            if stream.read(len(magic)) != magic:
                raise ValueError(f"pack: wrong {fmt} signature")
        restore_ns = timed("restore", command(restore, executable, source, paths),
                           restored if restore_cwd == "restored" else source)
        actual = tree(restored)
        if actual != expected:
            missing = len(expected.keys() - actual.keys())
            extra = len(actual.keys() - expected.keys())
            changed = sum(actual[key] != expected[key] for key in expected.keys() & actual.keys())
            raise ValueError(f"restored tree differs ({missing} missing, {extra} extra, {changed} changed)")
        return {"archive_bytes": archive.stat().st_size, "pack_ns": pack_ns, "restore_ns": restore_ns,
                "archive_sha256": file_hash(archive), "verified": 1, "status": "measured"}


def run_case(args, name, case, manifests, executables, tools, runner_hash):
    source, expected, fixture = case
    raw, summary, host = (args.results / f"program-finals-{name}{suffix}"
                          for suffix in (".csv", "-summary.csv", "-host.json"))
    folders = {"lab", "jar", "bandizip", "nanazip", "sevenzip", "rar", "tar"}
    if set(executables) != folders:
        raise ValueError("finals must use only the seven pinned console tools")
    rng = random.Random(SEED)
    rows = []
    start = datetime.now(timezone.utc).isoformat()
    with raw.open("x", newline="", encoding="utf-8") as sink:
        writer = csv.DictWriter(sink, fieldnames=FIELDS)
        writer.writeheader()
        for trial in range(3):
            order = list(PROFILES)
            rng.shuffle(order)
            for position, method in enumerate(order):
                tool, extension, *_ = PROFILES[method]
                row = {"phase": "warmup" if trial == 0 else "measure", "round": trial, "position": position,
                       "case": name, "method": method, "files": fixture["file_count"],
                       "input_bytes": fixture["raw_bytes"], "program": tools[tool]["program"], "format": extension}
                try:
                    row.update(measure(PROFILES[method], executables[tool], source, expected, args.scratch))
                except OSError as error:
                    row.update(verified=0, status="failed", error=f"archive or output I/O error {error.errno}")
                except (RuntimeError, ValueError) as error:
                    row.update(verified=0, status="failed", error=str(error))
                writer.writerow(row)
                sink.flush()
                rows.append(row)
                print(f"{name} {trial} {method} {row['status']} {row.get('error', '')}", flush=True)
    summarize(rows, summary)
    metadata = {
        "lane": "Windows program finals", "started_utc": start,
        "finished_utc": datetime.now(timezone.utc).isoformat(), "os": platform.platform(),
        "cpu": platform.processor(), "python": platform.python_version(), "psutil": psutil.__version__,
        "affinity_logical_cpu": args.core, "scratch_volume": args.scratch.drive, "seed": SEED,
        "timed_rounds": 2, "unscored_warmups": 1, "expected_rows": len(PROFILES) * 3,
        "verified_rows": sum(row["verified"] for row in rows), "timeout_seconds": TIMEOUT,
        "runner_sha256": runner_hash, "fixture_manifests": manifests,
        "cases": {name: {key: fixture[key] for key in ("file_count", "raw_bytes", "path_order_tree_sha256")}},
        "tools": tools, "profiles": {method: {"tool": tool, "extension": fmt, "create": pack,
                                               "extract": restore, "extract_cwd": cwd}
                                      for method, (tool, fmt, pack, restore, cwd) in PROFILES.items()},
        "timing": "fresh scratch per cell, native subprocess wall time, cached inputs, randomized each round",
        "verification": "archive format signature and restored relative paths, file sizes and SHA-256",
        "windows_process_creation": "CREATE_NO_WINDOW on every native invocation, stdin DEVNULL for timed trials",
        "concurrent_work": "Other tasks can share the OS cache, volume I/O, and memory subsystem.",
    }
    with host.open("x", encoding="utf-8") as sink:
        json.dump(metadata, sink, indent=2)
        sink.write("\n")
    print(f"{name} finalized with {metadata['verified_rows']}/{metadata['expected_rows']} verified", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", type=Path, nargs=2, action="append", required=True, metavar=("ROOT", "MANIFEST"))
    for key in ("tools", "rar", "rar-package", "sevenzip", "lab", "scratch", "results"):
        parser.add_argument(f"--{key}", type=Path, required=True)
    parser.add_argument("--tar", type=Path, default=Path(os.environ["SystemRoot"]) / "System32/tar.exe")
    parser.add_argument("--core", type=int, default=10)
    parser.add_argument("--case", action="append", choices=CASES)
    args = parser.parse_args()
    requested = set(args.case or CASES)
    runner_hash = file_hash(Path(__file__))
    for name in requested:
        if any(args.results.glob(f"program-finals-{name}*")):
            parser.error(f"output already exists for {name}")
    cases, manifests = load_cases(args.input)
    paths, tools = check_tools(args)
    process = psutil.Process()
    initial_affinity = process.cpu_affinity()
    try:
        process.cpu_affinity([args.core])
        for name in CASES:
            if name in requested:
                run_case(args, name, cases[name], manifests, paths, tools, runner_hash)
    finally:
        process.cpu_affinity(initial_affinity)


if __name__ == "__main__":
    main()

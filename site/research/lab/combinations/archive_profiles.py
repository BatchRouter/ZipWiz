"""Compare stock archive profiles with native create/restore and exact fixture verification."""

import argparse
import csv
from datetime import datetime, timezone
import json
from pathlib import Path
import platform
import random
import shutil
from statistics import median
import subprocess
import tempfile
import time

import psutil

from rivals import file_hash, tree


SEED = 606812
TIMED_ROUNDS = 2
TIMEOUT_SECONDS = 180
SEVENZIP_PIN = "dd3757f31c97e33776f2590317d4fb12f2da075db3dbb1e3f94d0f2a01d84ffa"
TAR_PIN = "a3ac62fd4cdf619a7c53f71ca3fe5fb42f72020975670ff29afe3603f6416a8e"
COLUMNS = ["phase", "round", "position", "case", "method", "files", "input_bytes",
           "archive_bytes", "pack_ns", "restore_ns", "archive_sha256", "verified"]
SCALE_PROFILES = ("7z-lzma2-1-solid", "7z-lzma2-7-solid", "zip-deflate-5",
                  "tar-gzip-9", "tar-xz-3", "tar-zstd-3")


def profiles():
    result = {}
    for level in (1, 5, 7):
        for solid, value in (("solid", "on"), ("nonsolid", "off")):
            result[f"7z-lzma2-{level}-{solid}"] = (
                "7za", "7z", ["-t7z", "-m0=LZMA2:d=16m:fb=64", f"-mx={level}", f"-ms={value}"])
    result["7z-lzma2-5-solid-dict1m"] = (
        "7za", "7z", ["-t7z", "-m0=LZMA2:d=1m:fb=64", "-mx=5", "-ms=on"])
    result["7z-lzma2-5-solid-fb32"] = (
        "7za", "7z", ["-t7z", "-m0=LZMA2:d=16m:fb=32", "-mx=5", "-ms=on"])
    result["7z-ppmd-solid-mem16m-order6"] = (
        "7za", "7z", ["-t7z", "-m0=PPMd:mem=16m:o=6", "-mx=5", "-ms=on"])
    for level in (1, 5, 9):
        result[f"zip-deflate-{level}"] = ("7za", "zip", ["-tzip", "-mm=Deflate", f"-mx={level}"])
    for name, suffix, flag, levels, extra in (
        ("gzip", "gz", "-z", (1, 9), ",gzip:!timestamp"),
        ("bzip2", "bz2", "-j", (1, 9), ""),
        ("xz", "xz", "-J", (1, 3), ",xz:threads=1"),
        ("zstd", "zst", "--zstd", (3,), ""),
    ):
        for level in levels:
            result[f"tar-{name}-{level}"] = (
                "bsdtar", f"tar.{suffix}",
                [flag, "--options", f"{name}:compression-level={level}{extra}"])
    return result


def command_templates(tool, options):
    if tool == "7za":
        flags = ["-mmt=1", "-bd", "-bb0"]
        return (["a", *options, *flags, "{archive}", "."],
                ["x", *flags, "-o{restored}", "{archive}"])
    return (["-cf", "{archive}", "--format=ustar", *options, "."],
            ["-xf", "{archive}", "-C", "{restored}"])


def timed(argv, cwd):
    start = time.perf_counter_ns()
    result = subprocess.run(argv, cwd=cwd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                            timeout=TIMEOUT_SECONDS)
    elapsed = time.perf_counter_ns() - start
    if result.returncode:
        detail = result.stderr.decode(errors="replace").strip()
        raise RuntimeError(f"{argv} exited {result.returncode}: {detail}")
    return elapsed


def checked_source(root, manifest):
    data = json.loads(manifest.read_text(encoding="utf-8-sig"))
    sources = {}
    for case in data["cases"]:
        path = (root / case["name"]).resolve(strict=True)
        expected = {item["path"]: (item["bytes"], item["sha256"]) for item in case["files"]}
        if tree(path) != expected or len(expected) != case["file_count"]:
            raise ValueError(f"{path} differs from the original fixture manifest")
        if sum(size for size, _ in expected.values()) != case["raw_bytes"]:
            raise ValueError(f"fixture denominator differs for {path}")
        sources[case["name"]] = (path, expected, {
            key: case[key] for key in ("file_count", "raw_bytes", "path_order_tree_sha256")})
    return sources


def write_json(path, data, mode="w"):
    with path.open(mode, encoding="utf-8", newline="\n") as sink:
        json.dump(data, sink, indent=2)
        sink.write("\n")


def summarize(raw, summary, planned):
    measurements = {cell: [] for cell in planned}
    digests = {cell: set() for cell in planned}
    with raw.open(encoding="utf-8", newline="") as source:
        for row in csv.DictReader(source):
            cell = (row["case"], row["method"])
            if row["verified"] != "1":
                raise ValueError(f"unverified restore for {cell}")
            digests[cell].add(row["archive_sha256"])
            if row["phase"] == "measure":
                measurements[cell].append(row)
    columns = ["case", "method", "n", "files", "input_bytes", "archive_bytes", "archive_pct",
               "archive_digests_all_rounds", "pack_ms", "restore_ms", "pack_mib_s", "restore_mib_s",
               "pack_min_ms", "pack_max_ms", "restore_min_ms", "restore_max_ms"]
    with summary.open("x", encoding="utf-8", newline="") as sink:
        writer = csv.writer(sink)
        writer.writerow(columns)
        for cell, rows in sorted(measurements.items()):
            if len(rows) != TIMED_ROUNDS or len({row["archive_bytes"] for row in rows}) != 1:
                raise ValueError(f"missing measurements or unequal output sizes for {cell}")
            row = rows[0]
            original = int(row["input_bytes"])
            archive = int(row["archive_bytes"])
            pack = [int(item["pack_ns"]) / 1e6 for item in rows]
            restore = [int(item["restore_ns"]) / 1e6 for item in rows]
            rate = original * 1000 / 2**20
            values = [archive / original * 100, len(digests[cell]), median(pack), median(restore),
                      rate / median(pack), rate / median(restore), min(pack), max(pack),
                      min(restore), max(restore)]
            writer.writerow([*cell, len(rows), int(row["files"]), original, archive,
                             *(f"{v:.6f}" if isinstance(v, float) else v for v in values)])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for lane in ("dev", "transfer", "scale"):
        parser.add_argument(f"--{lane}", type=Path, required=True)
        parser.add_argument(f"--{lane}-manifest", type=Path, required=True)
    parser.add_argument("--sevenzip", type=Path, required=True)
    parser.add_argument("--tar", type=Path, default=shutil.which("tar"))
    parser.add_argument("--results", type=Path, required=True)
    parser.add_argument("--core", type=int, default=8)
    args = parser.parse_args()

    raw = args.results / "archive-profiles.csv"
    summary = args.results / "archive-profiles-summary.csv"
    host = args.results / "archive-profiles-host.json"
    for path in (raw, summary, host):
        if path.exists():
            parser.error(f"output already exists: {path}")
    executables = {"7za": args.sevenzip.resolve(strict=True), "bsdtar": args.tar.resolve(strict=True)}
    tools = {}
    for name, pinned_hash, version_args in (("7za", SEVENZIP_PIN, ["i"]),
                                            ("bsdtar", TAR_PIN, ["--version"])):
        exe = executables[name]
        if file_hash(exe) != pinned_hash:
            raise ValueError(f"{exe} differs from the original rival-lane executable")
        reported = subprocess.check_output([exe, *version_args], text=True, timeout=10).strip()
        tools[name] = {"filename": exe.name, "sha256": pinned_hash, "version": reported.splitlines()[0]}

    all_profiles = profiles()
    all_sources = {}
    manifests = {}
    cases = {}
    for lane, count in (("dev", 8), ("transfer", 2), ("scale", 1)):
        first = getattr(args, lane)
        manifest = getattr(args, f"{lane}_manifest")
        found = checked_source(first, manifest)
        if len(found) != count or all_sources.keys() & found.keys():
            raise ValueError(f"unexpected {lane} fixture set")
        manifests[lane] = {"filename": manifest.name, "sha256": file_hash(manifest)}
        all_sources.update(found)
        for name, (_, _, shape) in found.items():
            methods = list(SCALE_PROFILES) if lane == "scale" else list(all_profiles)
            cases[name] = {"lane": lane, "profiles": methods, **shape}
    if cases["enwik8"]["lane"] != "scale":
        raise ValueError("the scale fixture must be the full enwik8 case")

    profile_manifest = {}
    for method, (tool, suffix, options) in all_profiles.items():
        create, restore = command_templates(tool, options)
        executable = "{" + tool.upper() + "}"
        profile_manifest[method] = {
            "tool": tool, "extension": suffix, "create": [executable, *create],
            "restore": [executable, *restore],
        }
    planned = [(case, method) for case, info in cases.items() for method in info["profiles"]]
    identity = {
        "status": "running", "start_utc": datetime.now(timezone.utc).isoformat(),
        "os": platform.platform(), "cpu": platform.processor(), "python": platform.python_version(),
        "psutil": psutil.__version__, "affinity_logical_cpu": args.core,
        "physical_cores": psutil.cpu_count(logical=False), "logical_cores": psutil.cpu_count(),
        "fixture_manifests": manifests, "runner_sha256": file_hash(Path(__file__)),
        "seed": SEED, "timed_rounds": TIMED_ROUNDS, "unscored_warmups": 1,
        "timeout_seconds_per_native_process": TIMEOUT_SECONDS, "expected_rows": len(planned) * (TIMED_ROUNDS + 1),
        "scheduler": "Shuffle a new copy of manifest case/profile insertion order each round using one random.Random(seed)",
        "input_cache": "OS cache was not cleared between subprocesses",
        "scratch_volume": str(Path(tempfile.gettempdir()).drive),
        "concurrency": "CPU 2 stream sweep can share system cache, memory and volume I/O",
        "tools": tools, "cases": cases, "profiles": profile_manifest,
    }
    write_json(host, identity, "x")
    process = psutil.Process()
    original_affinity = process.cpu_affinity()
    process.cpu_affinity([args.core])
    rng = random.Random(SEED)
    tool_values = {name.upper(): str(exe) for name, exe in executables.items()}
    rows = 0
    try:
        with raw.open("x", encoding="utf-8", newline="") as sink:
            writer = csv.writer(sink)
            writer.writerow(COLUMNS)
            sink.flush()
            for round_number in range(TIMED_ROUNDS + 1):
                jobs = list(planned)
                rng.shuffle(jobs)
                for position, (case, method) in enumerate(jobs, 1):
                    source, expected, shape = all_sources[case]
                    profile = profile_manifest[method]
                    with tempfile.TemporaryDirectory(prefix="zipwiz-archive-") as fresh:
                        scratch = Path(fresh)
                        archive = scratch / f"sample.{profile['extension']}"
                        restored = scratch / "restored"
                        restored.mkdir()
                        values = {**tool_values, "archive": str(archive), "restored": str(restored)}
                        create = [value.format(**values) for value in profile["create"]]
                        restore = [value.format(**values) for value in profile["restore"]]
                        pack_ns = timed(create, source)
                        restore_ns = timed(restore, scratch)
                        if tree(restored) != expected:
                            raise ValueError(f"{case}/{method} restored tree mismatch")
                        writer.writerow(["warmup" if round_number == 0 else "measure", round_number,
                                         position, case, method, shape["file_count"], shape["raw_bytes"],
                                         archive.stat().st_size, pack_ns, restore_ns, file_hash(archive), 1])
                        sink.flush()
                        rows += 1
                    if rows % 20 == 0:
                        print(f"verified {rows}/{identity['expected_rows']} native runs", flush=True)
        if rows != identity["expected_rows"]:
            raise ValueError("number of observed runs differs from the registered plan")
        summarize(raw, summary, planned)
    finally:
        process.cpu_affinity(original_affinity)
    identity.update({"status": "complete", "end_utc": datetime.now(timezone.utc).isoformat(),
                     "verified_rows": rows, "raw_sha256": file_hash(raw), "summary_sha256": file_hash(summary)})
    write_json(host, identity)
    print(f"verified {rows}/{identity['expected_rows']} native runs", flush=True)


if __name__ == "__main__":
    main()

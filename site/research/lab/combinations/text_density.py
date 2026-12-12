"""Measure reversible English text layouts with a pinned external 7-Zip backend."""

import argparse
import csv
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import random
from statistics import median
import subprocess
import tempfile
from time import perf_counter_ns

import psutil

from desktop_profiles import FIELDS, TOOLS, summarize
from fixtures import update_tree_digest
from program_finals import TIMEOUT, timed
from rivals import file_hash, tree


SEED = 180812
PREFIX_BYTES = 4 * 1024 * 1024
FLAGS = ("-mmt=1", "-ms=off", "-mtm=off", "-mta=off", "-mtc=off", "-bd", "-bb0")
PPMD12 = ("-m0=PPMd:mem=128m:o=12", "-mx=5")
PROFILES = {
    "7z-lzma2-9-text": (None, ("-m0=LZMA2", "-mx=9")),
    "7z-ppmd-text-mem16m-order6": (None, ("-m0=PPMd:mem=16m:o=6", "-mx=5")),
    "7z-ppmd-text-mem128m-order12": (None, PPMD12),
    "text-case-ppmd-mem128m-order12": ("case", PPMD12),
    "text-words2048-ppmd-mem128m-order12": ("words", PPMD12),
}
EXTRA_FIELDS = ("body_bytes", "case_bytes", "layout_bytes")


def frozen_case(root, manifest, label):
    items = json.loads(manifest.read_text(encoding="utf-8-sig"))["cases"]
    info, = (case for case in items if case["name"] == label)
    expected = {item["path"]: (item["bytes"], item["sha256"]) for item in info["files"]}
    if len(expected) != 1 or info["file_count"] != 1 or tree(root) != expected:
        raise ValueError(f"frozen {label} fixture differs from the original manifest")
    if sum(length for length, _ in expected.values()) != info["raw_bytes"]:
        raise ValueError(f"unexpected size denominator for {label}")
    return expected, {key: info[key] for key in ("file_count", "raw_bytes", "path_order_tree_sha256")}


def prefix_case(root, parent_expected, scratch):
    target = scratch / "prefix"
    target.mkdir()
    parent, = parent_expected
    name = "enwik8-prefix"
    with (root / parent).open("rb") as file:
        prefix = file.read(PREFIX_BYTES)
    if len(prefix) != PREFIX_BYTES:
        raise ValueError("could not read the full enwik8 prefix")
    path = target / name
    path.write_bytes(prefix)
    os.utime(path, (1577836800, 1577836800))
    digest = hashlib.sha256(prefix).hexdigest()
    ordered_tree = hashlib.sha256()
    update_tree_digest(ordered_tree, name, prefix)
    return target, {name: (len(prefix), digest)}, {
        "file_count": 1,
        "raw_bytes": len(prefix),
        "file_sha256": digest,
        "path_order_tree_sha256": ordered_tree.hexdigest(),
        "derivation": {"parent_relative_path": parent, "parent_bytes": parent_expected[parent][0],
                       "parent_sha256": parent_expected[parent][1], "offset": 0, "length": len(prefix)},
    }


def measure(sevenzip, transform, source, expected, scratch, profile):
    mode, algorithm = profile
    with tempfile.TemporaryDirectory(prefix="text-density-trial-", dir=scratch) as area:
        work = Path(area)
        archive, restored = work / "archive.7z", work / "restored"
        restored.mkdir()
        if mode:
            staging = work / "layout"
            staging.mkdir()
            input_name, = expected
            native_cwd = staging
        else:
            native_cwd = source
        pack_start = perf_counter_ns()
        if mode:
            timed("layout encode", [transform, "encode", mode, source / input_name, staging], work)
        timed("archive create", [sevenzip, "a", "-t7z", *algorithm, *FLAGS, archive, "."], native_cwd)
        pack_ns = perf_counter_ns() - pack_start
        if not archive.is_file():
            raise ValueError("pack: missing expected 7z archive")
        with archive.open("rb") as file:
            if file.read(6) != b"7z\xbc\xaf\x27\x1c":
                raise ValueError("pack: wrong 7z archive signature")
        member_sizes = {}
        if mode:
            extracted = work / "extracted"
            extracted.mkdir()
            member_sizes = {"body_bytes": (staging / "body.bin").stat().st_size,
                            "case_bytes": (staging / "cases.bin").stat().st_size,
                            "layout_bytes": (staging / "layout.bin").stat().st_size}
        else:
            extracted = restored
        restore_start = perf_counter_ns()
        timed("archive extract", [sevenzip, "x", "-mmt=1", "-bd", "-bb0", f"-o{extracted}", archive], work)
        if mode:
            timed("layout decode", [transform, "decode", extracted, restored], work)
        restore_ns = perf_counter_ns() - restore_start
        if tree(restored) != expected:
            raise ValueError("native restore and optional layout decode differ from the original tree")
        return {"archive_bytes": archive.stat().st_size, "archive_sha256": file_hash(archive),
                "pack_ns": pack_ns, "restore_ns": restore_ns, "verified": 1,
                "status": "measured", **member_sizes}


def run_series(args, sevenzip, transform, cases):
    raw = args.results / "text-density.csv"
    rows = []
    process = psutil.Process()
    initial_affinity = process.cpu_affinity()
    try:
        process.cpu_affinity([args.core])
        with raw.open("x", newline="", encoding="utf-8") as sink:
            writer = csv.DictWriter(sink, fieldnames=(*FIELDS, *EXTRA_FIELDS))
            writer.writeheader()
            for case, (source, expected, info) in cases.items():
                rng = random.Random(SEED)
                for trial in range(3):
                    order = list(PROFILES)
                    rng.shuffle(order)
                    for position, method in enumerate(order):
                        mode, _ = PROFILES[method]
                        row = {"phase": "warmup" if trial == 0 else "measure", "round": trial,
                               "position": position, "case": case, "method": method, "files": 1,
                               "input_bytes": info["raw_bytes"], "format": "7z",
                               "program": "Rust text layout + 7-Zip" if mode else "7-Zip"}
                        try:
                            row.update(measure(sevenzip, transform, source, expected, args.scratch, PROFILES[method]))
                        except OSError as error:
                            row.update(verified=0, status="failed", error=f"archive or output I/O error {error.errno}")
                        except (RuntimeError, ValueError) as error:
                            row.update(verified=0, status="failed", error=str(error))
                        writer.writerow(row)
                        sink.flush()
                        rows.append(row)
                        print(f"{case} {trial} {method} {row['status']} {row.get('archive_bytes', '')} "
                              f"{row.get('error', '')}", flush=True)
                for method in PROFILES:
                    trials = [r for r in rows if r["case"] == case and r["method"] == method and r["phase"] == "measure"]
                    if len(trials) == 2 and all(r["verified"] for r in trials):
                        print(f"{case} {method}: {trials[0]['archive_bytes']} bytes, "
                              f"pack {median(r['pack_ns'] for r in trials) / 1e6:.3f} ms, "
                              f"restore {median(r['restore_ns'] for r in trials) / 1e6:.3f} ms", flush=True)
    finally:
        process.cpu_affinity(initial_affinity)
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("sevenzip", "transform", "dickens", "dickens-manifest", "enwik8", "enwik8-manifest", "scratch", "results"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    parser.add_argument("--core", type=int, default=10)
    args = parser.parse_args()
    for path in (args.results / "text-density.csv", args.results / "text-density-summary.csv",
                 args.results / "text-density-host.json"):
        if path.exists():
            parser.error(f"output already exists: {path.name}")
    sevenzip = args.sevenzip.resolve(strict=True)
    transform = args.transform.resolve(strict=True)
    seven_hash = file_hash(sevenzip)
    if seven_hash != TOOLS["sevenzip"][3]:
        raise ValueError("7-Zip binary differs from the pinned 26.06 x64 console")
    transform_hash = file_hash(transform)
    runner_hash = file_hash(Path(__file__))
    started = datetime.now(timezone.utc).isoformat()
    dickens_root = args.dickens.resolve(strict=True)
    enwik8_root = args.enwik8.resolve(strict=True)
    dickens, dickens_info = frozen_case(dickens_root, args.dickens_manifest, "silesia-dickens")
    enwik8, _ = frozen_case(enwik8_root, args.enwik8_manifest, "enwik8")
    with tempfile.TemporaryDirectory(prefix="text-density-input-", dir=args.scratch) as temporary:
        cases = {"silesia-dickens": (dickens_root, dickens, dickens_info),
                 "enwik8-prefix": prefix_case(enwik8_root, enwik8, Path(temporary))}
        rows = run_series(args, sevenzip, transform, cases)
    summarize(rows, args.results / "text-density-summary.csv")
    profiles = {}
    for name, (mode, algorithm) in PROFILES.items():
        profiles[name] = {"tool": "rust_7z" if mode else "sevenzip", "extension": "7z",
                          "layout": mode, "create": ["7za", "a", "-t7z", *algorithm, *FLAGS, "{archive}", "."],
                          "extract": ["7za", "x", "-mmt=1", "-bd", "-bb0", "-o{destination}", "{archive}"]}
        if mode:
            profiles[name]["preprocess"] = ["text-density", "encode", mode, "{source_file}", "{staging}"]
            profiles[name]["inverse"] = ["text-density", "decode", "{extracted}", "{restore_root}"]
    rust = subprocess.run(["rustc", "-Vv"], check=True, capture_output=True, timeout=15,
                          creationflags=subprocess.CREATE_NO_WINDOW).stdout.decode().strip()
    crate = Path(__file__).with_name("text-density")
    metadata = {
        "lane": "Text density pilot", "started_utc": started,
        "finished_utc": datetime.now(timezone.utc).isoformat(), "os": platform.platform(),
        "cpu": platform.processor(), "python": platform.python_version(), "psutil": psutil.__version__,
        "affinity_logical_cpu": args.core, "scratch_volume": args.scratch.drive, "seed": SEED,
        "timed_rounds": 2, "unscored_warmups": 1, "timeout_seconds": TIMEOUT,
        "expected_case_methods": {name: list(PROFILES) for name in cases},
        "expected_rows": len(cases) * len(PROFILES) * 3,
        "verified_rows": sum(row["verified"] for row in rows), "runner_sha256": runner_hash,
        "fixture_manifests": {args.dickens_manifest.name: file_hash(args.dickens_manifest),
                              args.enwik8_manifest.name: file_hash(args.enwik8_manifest)},
        "cases": {name: info for name, (_, _, info) in cases.items()},
        "tools": {"sevenzip": {"program": "7-Zip", "version": TOOLS["sevenzip"][1],
                               "executable_sha256": seven_hash},
                  "rust_7z": {"program": "Rust text layout + 7-Zip", "version": "text-density 0.1.0",
                              "executable_sha256": transform_hash, "rustc": rust, "build_profile": "release",
                              "source_sha256": file_hash(crate / "src/main.rs"),
                              "external_7za_sha256": seven_hash}},
        "profiles": profiles,
        "method": "fresh scratch, inherited pin, native process wall time; Rust layout and inverse included",
        "verification": "complete 7z output size; verify signature and exact restored filename, size and SHA-256",
        "file_metadata": "7z timestamp fields disabled for all profiles; verify names and contents",
    }
    with (args.results / "text-density-host.json").open("x", encoding="utf-8") as sink:
        json.dump(metadata, sink, indent=2)
        sink.write("\n")


if __name__ == "__main__":
    main()

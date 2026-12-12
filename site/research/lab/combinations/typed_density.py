"""Time complete single-file typed archives against pinned Windows consoles."""

import argparse
from collections import defaultdict
import csv
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import platform
import random
import shutil
from statistics import median
import subprocess
import tempfile

import psutil

from desktop_profiles import FIELDS
from program_finals import TIMEOUT, timed
from rar_profiles import PACKAGES, RAR_CREATE, RAR_EXTRACT, SEVEN_CREATE, SEVEN_EXTRACT, signature
from rivals import file_hash, tree
from stock_profiles import TAR_MTIME, verify_tree


SEED = 817316
ROUNDS = 3
MAGIC = {"zwtd": b"ZWTDENS\x01", "7z": b"7z\xbc\xaf\x27\x1c", "rar": b"Rar!\x1a\x07\x01\x00"}
CASES = ("dwd-hamburg", "numeric")
SUMMARY_FIELDS = ("case", "method", "program", "format", "n", "files", "input_bytes",
                  "archive_bytes", "archive_pct", "pack_ms", "restore_ms", "pack_min_ms",
                  "pack_max_ms", "restore_min_ms", "restore_max_ms", "distinct_archive_digests",
                  "verified")


def lab_profiles():
    for level in (3, 8, 16):
        for layout, label in (("plain", "plain"), ("typed", "typed-split-bytedelta")):
            yield f"{label}-zstd{level}", (
                "typed", "zwtd", ("create", layout, str(level), "{member}", "{archive}"),
                ("extract", "{archive}", "{restored}"),
            )


PROFILES = dict(lab_profiles())
CASE_METHODS = {"numeric": list(PROFILES)}
for level in (5, 9):
    PROFILES[f"7z-lzma2-{level}-solid"] = (
        "sevenzip", "7z", ("a", "-t7z", "-m0=LZMA2", f"-mx={level}", "-ms=on", *SEVEN_CREATE,
                           "{archive}", "{member}"),
        ("x", *SEVEN_EXTRACT, "-o{restored}", "{archive}"),
    )
PROFILES["rar5-solid-best"] = (
    "rar", "rar", ("a", *RAR_CREATE, "-m5", "-s", "-md32m", "{archive}", "{member}"),
    ("x", *RAR_EXTRACT, "{archive}", "{restored_dir}"),
)
CASE_METHODS["dwd-hamburg"] = list(PROFILES)


def probe(argv):
    result = subprocess.run(argv, capture_output=True, stdin=subprocess.DEVNULL, timeout=30,
                            creationflags=subprocess.CREATE_NO_WINDOW)
    return (result.stdout + result.stderr).decode("utf-8", errors="replace")


def tools(args):
    paths = {tool: getattr(args, tool).resolve(strict=True) for tool in ("typed", "sevenzip", "rar")}
    assets = {"installer_sha256": args.rar_package, "rar_sha256": paths["rar"],
              "license_sha256": paths["rar"].with_name("License.txt"), "sevenzip_sha256": paths["sevenzip"]}
    hashes = {key: file_hash(path) for key, path in assets.items()}
    for key, digest in hashes.items():
        if digest != PACKAGES[key]:
            raise ValueError(f"{key} does not match the previous native-tool benchmark pin")
    signatures = {name: signature(path) for name, path in (("package", args.rar_package), ("console", paths["rar"]))}
    seven = probe([paths["sevenzip"], "i"])
    rar = probe([paths["rar"], "-?"])
    typed = probe([paths["typed"], "--version"]).strip()
    if "7-Zip (a) 26.06 (x64)" not in seven:
        raise ValueError("expected the pinned 7-Zip 26.06 x64 console")
    if "RAR 7.23 x64" not in rar or "Trial version" not in rar or "expired" in rar.lower():
        raise ValueError("expected the working vendor RAR 7.23 trial console")
    if not typed.startswith("ZipWiz typed lab 0.1.0") or "Zstd 1.6.0" not in typed:
        raise ValueError("unexpected typed experiment executable or linked Zstd version")
    package = Path(__file__).with_name("typed-density")
    return paths, {
        "typed": {"program": "ZipWiz typed lab", "version": typed,
                  "executable": paths["typed"].name, "executable_sha256": file_hash(paths["typed"]),
                  "rustc": probe(["rustc", "-Vv"]).strip(),
                  "build": "cargo build --release --locked --offline",
                  "source_sha256": {name: file_hash(package / name)
                                    for name in ("Cargo.toml", "Cargo.lock", "src/main.rs")}},
        "sevenzip": {"program": "7-Zip", "version": "26.06 x64 (7za)",
                     "executable": paths["sevenzip"].name, "executable_sha256": hashes["sevenzip_sha256"],
                     "upstream": "https://www.7-zip.org/download.html"},
        "rar": {"program": "WinRAR", "version": "RAR 7.23 x64 trial",
                "executable": paths["rar"].name, "executable_sha256": hashes["rar_sha256"],
                "package_sha256": hashes["installer_sha256"], "license_sha256": hashes["license_sha256"],
                "package_url": "https://www.rarlab.com/rar/winrar-x64-723.exe", "signatures": signatures},
    }


def fixtures(specifications, workspace):
    selected, manifests = {}, {}
    for root, manifest in specifications:
        payload = manifest.read_bytes()
        manifests[manifest.name] = file_hash(manifest)
        for fixture in json.loads(payload)["cases"]:
            case = fixture["name"]
            if case not in CASES:
                continue
            if case in selected or fixture["file_count"] != 1:
                raise ValueError(f"expected a distinct one-file manifest entry for {case}")
            source = root / case
            verify_tree(source, fixture)
            member, = fixture["files"]
            if Path(member["path"]).name != member["path"]:
                raise ValueError(f"expected a basename in {case}")
            private = workspace / case
            private.mkdir()
            staged = private / member["path"]
            shutil.copyfile(source / member["path"], staged)
            os.utime(staged, (TAR_MTIME, TAR_MTIME))
            expected = {staged.name: (member["bytes"], member["sha256"])}
            if tree(private) != expected:
                raise ValueError(f"private copy differs on {case}")
            selected[case] = (staged, fixture, expected)
    if set(selected) != set(CASES):
        raise ValueError(f"required fixture manifests are missing cases: {sorted(set(CASES) - set(selected))}")
    return selected, manifests


def measure(profile, executable, source, expected, scratch):
    _, fmt, pack, restore = profile
    with tempfile.TemporaryDirectory(prefix="trial-", dir=scratch) as area:
        work = Path(area)
        archive, restored = work / f"archive.{fmt}", work / "restored"
        restored.mkdir()
        paths = {"member": source.name, "archive": str(archive), "restored": str(restored),
                 "restored_dir": str(restored) + os.sep}
        encode = [executable, *(arg.format(**paths) for arg in pack)]
        pack_ns = timed("pack", encode, source.parent)
        with archive.open("rb") as stream:
            if stream.read(len(MAGIC[fmt])) != MAGIC[fmt]:
                raise ValueError(f"wrong {fmt} archive signature")
        decode = [executable, *(arg.format(**paths) for arg in restore)]
        restore_ns = timed("restore", decode, work)
        if tree(restored) != expected or {entry.name for entry in restored.iterdir()} != set(expected):
            raise ValueError("restored filename, length or SHA-256 differs")
        return {"archive_bytes": archive.stat().st_size, "pack_ns": pack_ns, "restore_ns": restore_ns,
                "archive_sha256": file_hash(archive), "verified": 1, "status": "measured"}


def summarize(rows, destination):
    groups = defaultdict(list)
    for row in rows:
        groups[row["case"], row["method"]].append(row)
    with destination.open("x", encoding="utf-8", newline="") as sink:
        writer = csv.DictWriter(sink, fieldnames=SUMMARY_FIELDS)
        writer.writeheader()
        for cell, trials in sorted(groups.items()):
            measured = [row for row in trials if row["phase"] == "measure"]
            if len(measured) != ROUNDS or any(row["verified"] != 1 for row in trials):
                continue
            if len({row["archive_bytes"] for row in trials}) != 1:
                raise ValueError(f"archive length varied for {cell}")
            first = measured[0]
            pack = [row["pack_ns"] / 1e6 for row in measured]
            restore = [row["restore_ns"] / 1e6 for row in measured]
            writer.writerow({
                **{key: first[key] for key in SUMMARY_FIELDS if key in first}, "n": len(measured),
                "archive_pct": f"{100 * first['archive_bytes'] / first['input_bytes']:.6f}",
                "pack_ms": median(pack), "restore_ms": median(restore),
                "pack_min_ms": min(pack), "pack_max_ms": max(pack),
                "restore_min_ms": min(restore), "restore_max_ms": max(restore),
                "distinct_archive_digests": len({row["archive_sha256"] for row in trials}),
            })


def run(args, outputs):
    raw, summary, host = outputs
    executables, tool_info = tools(args)
    rng = random.Random(SEED)
    planned = [(case, method) for case in CASES for method in CASE_METHODS[case]]
    process = psutil.Process()
    initial_affinity = process.cpu_affinity()
    rows = []
    with tempfile.TemporaryDirectory(prefix="typed-density-", dir=args.scratch) as area:
        workspace = Path(area)
        inputs, manifests = fixtures(args.input, workspace)
        start = datetime.now(timezone.utc).isoformat()
        try:
            process.cpu_affinity([args.core])
            with raw.open("x", encoding="utf-8", newline="") as sink:
                writer = csv.DictWriter(sink, fieldnames=FIELDS)
                writer.writeheader()
                for trial in range(ROUNDS + 1):
                    order = planned.copy()
                    rng.shuffle(order)
                    for position, (case, method) in enumerate(order):
                        source, fixture, expected = inputs[case]
                        tool, fmt, *_ = PROFILES[method]
                        row = {"phase": "warmup" if trial == 0 else "measure", "round": trial,
                               "position": position, "case": case, "method": method, "files": 1,
                               "input_bytes": fixture["raw_bytes"], "program": tool_info[tool]["program"],
                               "format": fmt}
                        try:
                            row.update(measure(PROFILES[method], executables[tool], source, expected, workspace))
                        except OSError as error:
                            row.update(verified=0, status="failed", error=f"archive or output I/O error {error.errno}")
                        except (RuntimeError, ValueError) as error:
                            row.update(verified=0, status="failed", error=str(error))
                        writer.writerow(row)
                        sink.flush()
                        rows.append(row)
                        print(case, trial, method, row["status"], row.get("error", ""), flush=True)
        finally:
            process.cpu_affinity(initial_affinity)
    summarize(rows, summary)
    verified = sum(row["verified"] for row in rows)
    meta = {
        "lane": "Windows typed single-file density experiment", "started_utc": start,
        "finished_utc": datetime.now(timezone.utc).isoformat(), "os": platform.platform(),
        "cpu": platform.processor(), "python": platform.python_version(), "psutil": psutil.__version__,
        "logical_cpu_count": psutil.cpu_count(), "affinity_logical_cpu": args.core,
        "scratch_volume": args.scratch.drive, "seed": SEED, "timed_rounds": ROUNDS,
        "unscored_warmups": 1, "expected_rows": len(planned) * (ROUNDS + 1), "verified_rows": verified,
        "timeout_seconds": TIMEOUT, "runner_sha256": file_hash(Path(__file__)),
        "fixture_manifests": manifests, "expected_case_methods": CASE_METHODS,
        "cases": {case: {key: fixture[key] for key in ("file_count", "raw_bytes", "path_order_tree_sha256", "files")}
                  for case, (_, fixture, _) in inputs.items()},
        "tools": tool_info,
        "profiles": {method: {"tool": tool, "extension": fmt, "create": pack, "extract": restore}
                     for method, (tool, fmt, pack, restore) in PROFILES.items()},
        "verification": "format signature, exactly one original basename, whole original length and SHA-256",
        "timing": "native file-to-file subprocess wall time, cached inputs, one logical CPU and fresh outputs",
        "schema": "Explicit typed mode requires whole 16-byte rows with four interleaved little-endian 32-bit fields.",
        "metadata": "Portable UTF-8 basename, original length, layout tag, Blake3 content and whole wire checks.",
        "concurrency": "Shared NTFS volume and Windows host with other tasks. No fsync inside timed commands.",
    }
    with host.open("x", encoding="utf-8") as sink:
        json.dump(meta, sink, indent=2)
        sink.write("\n")
    if verified != len(rows):
        raise SystemExit(f"{verified}/{len(rows)} verified. See raw results.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", type=Path, nargs=2, action="append", required=True, metavar=("ROOT", "MANIFEST"))
    for name in ("typed", "sevenzip", "rar", "rar-package", "scratch", "results"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    parser.add_argument("--core", type=int, default=4)
    args = parser.parse_args()
    outputs = [args.results / ("typed-density" + suffix) for suffix in (".csv", "-summary.csv", "-host.json")]
    if any(path.exists() for path in outputs):
        parser.error("typed-density outputs already exist")
    run(args, outputs)


if __name__ == "__main__":
    main()

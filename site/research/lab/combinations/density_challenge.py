#!/usr/bin/env python3
"""Compare whole archives using a compact Rust prototype and native archive controls."""

import argparse
from collections import defaultdict
import csv
from dataclasses import dataclass
import json
import os
from pathlib import Path
import platform
import random
import resource
import subprocess
import tempfile
from statistics import median
from time import perf_counter_ns

from linux_archivers import (
    FIELDS,
    LAB_REVISION,
    get_version,
    invoke,
    make_environment,
    manifest,
    public_fixtures,
    sha256,
)


CASES = ("ripgrep", "zstd-releases")
PROTOTYPE = "ZipWiz density prototype"


@dataclass(frozen=True)
class Recipe:
    id: str
    program: str
    format: str
    tools: tuple[str, ...]
    args: tuple[str, ...]


def density(codec, layout, storage):
    return Recipe(
        f"density-{layout}-{codec}-{storage}", PROTOTYPE,
        f"ZWD {codec.upper()} / {layout} / {storage}",
        ("zipwiz-density", "xz") if codec.startswith("xz") else ("zipwiz-density",),
        (codec, layout, storage),
    )


RECIPES = (
    Recipe("7zz-lzma2-5", "7-Zip", "solid 7z LZMA2 level 5", ("7zz",),
           ("-m0=LZMA2", "-mx=5")),
    Recipe("7zz-lzma2-9", "7-Zip", "solid 7z LZMA2 level 9", ("7zz",),
           ("-m0=LZMA2", "-mx=9", "-mqs=off")),
    Recipe("7zz-lzma2-9-type", "7-Zip", "solid 7z LZMA2 level 9 / type sort", ("7zz",),
           ("-m0=LZMA2", "-mx=9", "-mqs=on")),
    Recipe("7zz-lzma2-9-text-type", "7-Zip", "solid 7z LZMA2 level 9 / type sort / pb=0", ("7zz",),
           ("-m0=LZMA2:d=32m:fb=273:lc=3:lp=0:pb=0", "-mx=9", "-mqs=on")),
    Recipe("7zz-ppmd-6-16m", "7-Zip", "solid 7z PPMd order 6 / 16 MiB", ("7zz",),
           ("-m0=PPMd:o=6:mem=16m", "-mx=9")),
    Recipe("7zz-ppmd-6-64m", "7-Zip", "solid 7z PPMd order 6 / 64 MiB", ("7zz",),
           ("-m0=PPMd:o=6:mem=64m", "-mx=9")),
    Recipe("gnu-tar-xz6", "GNU tar", "tar+XZ level 6", ("tar", "xz"), ()),
    Recipe("lab-solid-zstd8", "ZipWiz Lab", "ZWL path-solid-zstd8", ("zipwiz-lab",),
           ("path-solid-zstd8",)),
    Recipe("lab-auto", "ZipWiz Lab", "ZWL auto-sampled-v1", ("zipwiz-lab",),
           ("auto-sampled-v1",)),
    Recipe("lab-cdc-dedup", "ZipWiz Lab", "ZWL path-cdc64k-zstd3-raw-dedup", ("zipwiz-lab",),
           ("path-cdc64k-zstd3-raw-dedup",)),
    density("xz9", "path", "plain"),
    density("xz9", "type", "plain"),
    density("xz9", "type", "dedup"),
    density("xz9", "history", "dedup"),
    density("xz9e", "type", "dedup"),
    density("xz9e-pb0", "type", "dedup"),
    density("zstd16", "path", "plain"),
    density("zstd22", "path", "dedup"),
    density("zstd22", "type", "dedup"),
    density("zstd22", "history", "dedup"),
)


def trial(recipe, binaries, args, source, expected, scratch):
    archive = scratch / "archive"
    target = scratch / "restored"
    env = make_environment(args, scratch)
    env["ZIPWIZ_DENSITY_XZ"] = str(binaries["xz"])

    def run(tool, *values, cwd=source):
        invoke([binaries[tool], *values], cwd, env, args.timeout)

    if recipe.program == "7-Zip":
        archive = archive.with_suffix(".7z")
        # Give 7-Zip exactly the file list used by all portable manifest checks.
        members = scratch / "members.txt"
        members.write_text("\n".join(sorted(expected)) + "\n", encoding="utf-8")
    elif recipe.program == "GNU tar":
        target.mkdir()
    start = perf_counter_ns()
    if recipe.program == "7-Zip":
        run("7zz", "a", "-t7z", "-mmt=1", "-ms=on", "-scsUTF-8", "-mtm=off", "-mta=off",
            "-mtc=off", *recipe.args, archive, f"@{members}")
    elif recipe.program == "GNU tar":
        run("tar", "-cJf", archive, ".")
    else:
        run(recipe.tools[0], "create", *recipe.args, source, archive)
    pack_ns = perf_counter_ns() - start
    archive_bytes = archive.stat().st_size
    if not archive_bytes:
        raise ValueError("tool produced no archive")
    checksum = sha256(archive)

    start = perf_counter_ns()
    if recipe.program == "7-Zip":
        run("7zz", "x", "-mmt=1", "-y", f"-o{target}", archive, cwd=scratch)
    elif recipe.program == "GNU tar":
        run("tar", "-xJf", archive, "-C", target, cwd=scratch)
    else:
        run(recipe.tools[0], "extract", archive, target, cwd=scratch)
    restore_ns = perf_counter_ns() - start
    if manifest(target) != expected:
        raise ValueError("restored file paths, sizes, or SHA-256 digests differ")
    return {
        "archive_bytes": archive_bytes, "archive_sha256": checksum,
        "pack_ns": pack_ns, "restore_ns": restore_ns,
    }


def options():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixture-root", required=True, type=Path)
    parser.add_argument("--validation-root", required=True, type=Path)
    parser.add_argument("--lab", required=True, type=Path)
    parser.add_argument("--density", required=True, type=Path)
    parser.add_argument("--source", required=True, type=Path, help="density Rust source and Cargo lock directory")
    parser.add_argument("--7zz", dest="sevenzip", required=True, type=Path)
    parser.add_argument("--scratch", required=True, type=Path)
    parser.add_argument("--output-dir", required=True, type=Path)
    parser.add_argument("--rustc-receipt", type=Path)
    parser.add_argument("--cases", nargs="+", choices=CASES, default=CASES)
    parser.add_argument("--methods", nargs="+", choices=[recipe.id for recipe in RECIPES])
    parser.add_argument("--cpu", type=int, default=8)
    parser.add_argument("--warmups", type=int, default=1)
    parser.add_argument("--rounds", type=int, default=2)
    parser.add_argument("--timeout", type=int, default=240)
    parser.add_argument("--seed", type=int, default=0x5EED)
    args = parser.parse_args()
    if args.rounds < 1 or args.warmups not in (0, 1) or args.timeout < 1:
        parser.error("rounds and timeout must be positive, and warmups must be zero or one")
    args.prefix = Path("/nonexistent")
    return args


def write_summary(output, rows, rounds):
    grouped = defaultdict(list)
    for row in rows:
        grouped[row["case"], row["method"]].append(row)
    summary = []
    fields = ("case", "method", "program", "complete", "verified_measured_runs", "expected_measured_runs",
              "median_archive_bytes", "median_pack_ns", "median_restore_ns", "error")
    for (case, method), trials in sorted(grouped.items()):
        good = [row for row in trials if row["phase"] == "measured" and row["verified"]]
        complete = all(row["verified"] for row in trials)
        item = {"case": case, "method": method, "program": trials[0]["program"],
                "complete": int(complete), "verified_measured_runs": len(good),
                "expected_measured_runs": rounds}
        if complete:
            for field in ("archive_bytes", "pack_ns", "restore_ns"):
                item["median_" + field] = median(row[field] for row in good)
        else:
            item["error"] = next(row["error"] for row in trials if not row["verified"])
        summary.append(item)
    with output.open("w", newline="", encoding="utf-8") as file:
        writer = csv.DictWriter(file, fieldnames=fields)
        writer.writeheader()
        writer.writerows(summary)


def main():
    args = options()
    os.sched_setaffinity(0, {args.cpu})
    resource.setrlimit(resource.RLIMIT_FSIZE, (512 << 20, 512 << 20))
    args.output_dir.mkdir(parents=True, exist_ok=True)
    binaries = {"7zz": args.sevenzip, "xz": Path("/usr/bin/xz"), "tar": Path("/usr/bin/tar"),
                "zipwiz-density": args.density, "zipwiz-lab": args.lab}
    binaries = {name: path.resolve(strict=True) for name, path in binaries.items()}
    recipes = [recipe for recipe in RECIPES if not args.methods or recipe.id in args.methods]
    rng = random.Random(args.seed)
    rows = []
    with tempfile.TemporaryDirectory(prefix="density-challenge-", dir=args.scratch) as root:
        work = Path(root)
        pool = public_fixtures(args, work)
        env = make_environment(args, work)
        used = {tool for recipe in recipes for tool in recipe.tools}
        tools = {}
        for name in sorted(used):
            path = binaries[name]
            version = get_version(name, path, env, work, {})
            tools[name] = {
                "executable": path.name, "binary_sha256": sha256(path), "version": version,
            }
        source_hashes = {path.relative_to(args.source).as_posix(): sha256(path)
                         for path in [args.source / "Cargo.toml", args.source / "Cargo.lock",
                                      *sorted((args.source / "src").glob("*.rs"))]}
        host = {
            "platform": platform.platform(),
            "distribution": platform.freedesktop_os_release().get("PRETTY_NAME"),
            "processor": next((line.split(":", 1)[1].strip()
                               for line in Path("/proc/cpuinfo").read_text().splitlines()
                               if line.startswith("model name")), None),
            "cpu_affinity": sorted(os.sched_getaffinity(0)),
            "filesystem": subprocess.check_output(["stat", "-f", "-c", "%T", work], text=True).strip(),
            "warmups": args.warmups, "measured_rounds": args.rounds,
            "timeout_seconds_per_command": args.timeout, "seed": args.seed,
            "source_sha256": source_hashes, "frozen_lab_revision": LAB_REVISION,
            "rustc": args.rustc_receipt.read_text(encoding="utf-8") if args.rustc_receipt else None,
            "scope": "regular-file names, sizes and bytes. Single-file archive size. Linux wall-clock timing.",
            "cases": {name: pool[name][2] for name in args.cases},
            "expected_case_methods": {name: [r.id for r in recipes] for name in args.cases},
            "methods": [
                {"id": recipe.id, "program": recipe.program, "format": recipe.format, "category": "archive",
                 "tools": [tools[tool] for tool in recipe.tools], "arguments": recipe.args,
                 "experimental": recipe.program == PROTOTYPE}
                for recipe in recipes
            ],
        }
        failed_warmups = {}
        with (args.output_dir / "density-challenge.csv").open("w", newline="", encoding="utf-8") as file:
            table = csv.DictWriter(file, fieldnames=FIELDS)
            table.writeheader()
            for case in args.cases:
                source, expected, info = pool[case]
                for phase, repeats in (("warmup", args.warmups), ("measured", args.rounds)):
                    for number in range(1, repeats + 1):
                        plan = recipes.copy()
                        rng.shuffle(plan)
                        for position, recipe in enumerate(plan, 1):
                            row = {"phase": phase, "round": number, "position": position,
                                   "case": case, "method": recipe.id, "program": recipe.program,
                                   "category": "archive", "files": info["file_count"],
                                   "input_bytes": info["raw_bytes"], "verified": 0}
                            key = (case, recipe.id)
                            if key in failed_warmups:
                                row.update(status="unavailable", error=failed_warmups[key])
                            else:
                                with tempfile.TemporaryDirectory(prefix="sample-", dir=work) as temporary:
                                    try:
                                        row.update(trial(recipe, binaries, args, source, expected, Path(temporary)))
                                        row.update(status="ok", verified=1)
                                    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
                                        message = str(error).replace(str(temporary), "<sample>").replace("\n", " ")[:500]
                                        row.update(status="failed", error=message)
                                        if phase == "warmup":
                                            failed_warmups[key] = message
                            rows.append(row)
                            table.writerow(row)
                            file.flush()
                            print(case, phase, number, recipe.id, row["status"],
                                  row.get("archive_bytes", row.get("error", "")), flush=True)
        write_summary(args.output_dir / "density-challenge-summary.csv", rows, args.rounds)
        (args.output_dir / "density-challenge-host.json").write_text(
            json.dumps(host, indent=2, sort_keys=True) + "\n", encoding="utf-8",
        )


if __name__ == "__main__":
    main()

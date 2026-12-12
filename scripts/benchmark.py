"""Time complete ZipWiz and reference archive workflows on pinned public fixtures."""

import argparse
from collections import Counter, defaultdict
import csv
from dataclasses import dataclass
import hashlib
import json
from pathlib import Path, PurePosixPath
import platform
import random
import statistics
import subprocess
import tempfile
import time

import psutil

from benchmark_fixtures import EXPECTED_TREES, FIXED_MTIME, fix_times, inventory


MAGIC = bytes.fromhex("5a 57 5a 1a 42 52 01 0a")
PROTOCOL = "zipwiz-product-v1"
CASES = ("ripgrep", "dwd-hamburg", "curl", "nushell")
SEED = 48317
FIELDS = (
    "case", "partition", "method", "tool", "phase", "round", "position",
    "file_count", "input_bytes", "input_tree_sha256", "archive_bytes", "archive_sha256",
    "create_ns", "restore_ns", "restored_tree_sha256", "matching_file_mtimes",
    "directory_count", "matching_directory_mtimes", "verified", "status", "error",
)


@dataclass(frozen=True)
class Profile:
    id: str
    tool: str
    extension: str
    create: tuple[str, ...]
    restore: tuple[str, ...]


def profiles():
    for preset in ("quick", "standard", "maximum"):
        yield Profile(f"zipwiz-{preset}", "zipwiz", ".zwz",
                      ("create", "{archive}", "{inputs}", "--preset", preset),
                      ("extract", "{archive}", "{restore}"))
    for identifier, codec, level in (("lzma2-5", "LZMA2", 5), ("lzma2-9", "LZMA2", 9),
                                     ("ppmd-7", "PPMd", 7)):
        yield Profile("7z-" + identifier, "7zip", ".7z",
                      ("a", "-t7z", "-m0=" + codec, f"-mx={level}", "-mmt=1", "-ms=on",
                       "-mtc=off", "-mta=off", "-bd", "-bb0", "{archive}", "{inputs}"),
                      ("x", "-bd", "-bb0", "-y", "-o{restore}", "{archive}"))
    for level in (3, 9):
        yield Profile(f"tar-zstd-{level}", "bsdtar", ".tar.zst",
                      ("-c", "--format=ustar", "--zstd",
                       f"--options=zstd:compression-level={level},zstd:threads=1",
                       "-f", "{archive}", "--", "{inputs}"),
                      ("-xf", "{archive}", "-C", "{restore}"))


def file_hash(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def json_output(path, data):
    with path.open("x", encoding="utf-8", newline="\n") as file:
        json.dump(data, file, ensure_ascii=False, indent=2)
        file.write("\n")


def expected_directories(expected):
    names = {PurePosixPath(file["path"]) for file in expected["files"]}
    folders = {parent.as_posix() for file in names for parent in file.parents if parent.name}
    return folders


def verify_restore(root, expected, *, include_outer_dir=False):
    actual = inventory(root)
    if actual != {key: expected[key] for key in actual}:
        raise ValueError("restored regular-file paths or byte digests differ")
    expected_dirs = expected_directories(expected)
    actual_dirs = {path.relative_to(root).as_posix() for path in root.rglob("*") if path.is_dir()}
    if actual_dirs != expected_dirs:
        raise ValueError("restored directory paths differ")
    matching_mtimes = sum((root / file["path"]).stat().st_mtime_ns == FIXED_MTIME * 1_000_000_000
                         for file in expected["files"])
    dirs = [root / directory for directory in expected_dirs]
    if include_outer_dir:
        dirs.append(root)
    matching_dir_mtimes = sum(directory.stat().st_mtime_ns == FIXED_MTIME * 1_000_000_000
                              for directory in dirs)
    return actual["path_order_tree_sha256"], matching_mtimes, len(dirs), matching_dir_mtimes


def write_args(executable, template, archive, inputs, restore):
    return [executable, *(argument for token in template for argument in (
        inputs if token == "{inputs}" else [token.format(archive=archive, restore=restore)]
    ))]


def invoke(argv, cwd, timeout, replacements):
    start = time.perf_counter_ns()
    try:
        completed = subprocess.run(argv, cwd=cwd, stdin=subprocess.DEVNULL,
                                   stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=timeout)
    except subprocess.TimeoutExpired:
        return time.perf_counter_ns() - start, "timeout", f"exceeded {timeout}s cap"
    elapsed = time.perf_counter_ns() - start
    if completed.returncode:
        detail = completed.stderr.decode("utf-8", errors="replace").strip()
        for path, replacement in replacements:
            detail = detail.replace(str(path), replacement).replace(path.as_posix(), replacement)
        return elapsed, "failed", f"exit {completed.returncode}: {detail[-800:]}"
    return elapsed, "ok", ""


def sample(profile, source, expected, executable, scratch, *, timeout):
    archive = scratch / ("packed" + profile.extension)
    restore = scratch / "restore"
    if profile.tool != "zipwiz":
        restore.mkdir()
    directory_archive = expected["file_count"] > 1
    inputs = [source.name if directory_archive else expected["files"][0]["path"]]
    if "/" in inputs[0] or inputs[0].startswith("-"):
        raise ValueError("expected a safe top-level input name")
    create = write_args(executable, profile.create, archive, inputs, restore)
    extract = write_args(executable, profile.restore, archive, inputs, restore)
    replacements = ((archive, "{archive}"), (restore, "{restore}"), (source, "{source}"),
                    (scratch, "{work}"), (executable, executable.name))
    result = {"verified": 0}
    create_ns, status, error = invoke(create, source.parent if directory_archive else source,
                                      timeout, replacements)
    result["create_ns"] = create_ns
    if status != "ok":
        return dict(result, status="create-" + status, error=error)
    if not archive.is_file():
        return dict(result, status="create-failed", error="expected output archive is missing")
    if profile.tool == "zipwiz":
        with archive.open("rb") as file:
            if file.read(len(MAGIC)) != MAGIC:
                return dict(result, status="create-failed", error="expected native ZWZ signature is missing")
    result.update(archive_bytes=archive.stat().st_size, archive_sha256=file_hash(archive))
    restore_ns, status, error = invoke(extract, scratch, timeout, replacements)
    result["restore_ns"] = restore_ns
    if status != "ok":
        return dict(result, status="restore-" + status, error=error)
    try:
        if directory_archive:
            if not restore.is_dir() or [item.name for item in restore.iterdir()] != [source.name]:
                raise ValueError("restored archive root name differs from input directory")
            restore = restore / source.name
        digest, mtime_count, dir_count, dir_mtime_count = verify_restore(
            restore, expected, include_outer_dir=directory_archive
        )
    except ValueError as exc:
        return dict(result, status="verify-failed", error=str(exc))
    return dict(result, verified=1, status="ok", restored_tree_sha256=digest,
                matching_file_mtimes=mtime_count, directory_count=dir_count,
                matching_directory_mtimes=dir_mtime_count)


def smoke_zipwiz(executable, workspace):
    data = workspace / "smoke-sources"
    data.mkdir()
    single = data / "note.txt"
    single.write_bytes(b"shipping ZipWiz smoke\n")
    folder = data / "subtree"
    folder.mkdir()
    member = "member-雪.txt"
    (folder / member).write_bytes(b"nested file\n")
    fix_times(data)

    def round_trip(label, inputs, expected):
        archive = workspace / f"smoke-{label}.zwz"
        restored = workspace / f"smoke-{label}-restore"
        subprocess.run([executable, "create", archive, *inputs, "--preset", "quick"],
                       cwd=workspace, check=True, stdout=subprocess.DEVNULL, timeout=30)
        subprocess.run([executable, "extract", archive, restored],
                       cwd=workspace, check=True, stdout=subprocess.DEVNULL, timeout=30)
        actual = {file["path"] for file in inventory(restored)["files"]}
        if actual != set(expected) or any((restored / path).read_bytes() != content for path, content in expected.items()):
            raise ValueError(f"{label} normal archive input naming smoke failed")
        if any((restored / path).stat().st_mtime_ns != FIXED_MTIME * 1_000_000_000 for path in expected):
            raise ValueError(f"{label} smoke did not restore the source file modification time")
        for directory in (path for path in restored.rglob("*") if path.is_dir()):
            if directory.stat().st_mtime_ns != FIXED_MTIME * 1_000_000_000:
                raise ValueError(f"{label} smoke did not restore the source directory modification time")

    round_trip("absolute-file", [single], {"note.txt": single.read_bytes()})
    round_trip("absolute-directory", [folder], {f"subtree/{member}": (folder / member).read_bytes()})


def view_tools(executables):
    tools = {}
    version_args = {"zipwiz": ["--version"], "7zip": ["i"], "bsdtar": ["--version"]}
    for name, executable in executables.items():
        text = subprocess.check_output([executable, *version_args[name]], stderr=subprocess.STDOUT,
                                       text=True, timeout=20)
        version = next(line.strip() for line in text.splitlines() if line.strip())
        tools[name] = {"executable": executable.name, "binary_sha256": file_hash(executable), "version": version}
    return tools


def build_activity():
    known = {"cargo", "rustc", "gcc", "cc1", "clang", "cl", "ninja", "cmake"}
    names = (Path(process.info["name"] or "").stem.casefold() for process in psutil.process_iter(("name",)))
    return dict(Counter(name for name in names if name in known))


def summarize(path, groups):
    with path.open("x", encoding="utf-8", newline="") as sink:
        writer = csv.writer(sink)
        writer.writerow(("case", "partition", "method", "tool", "file_count", "input_bytes",
                         "archive_bytes", "archive_min_bytes", "archive_max_bytes",
                         "create_ns", "restore_ns", "min_matching_file_mtimes",
                         "directory_count", "min_matching_directory_mtimes",
                         "measured_rounds", "verified_rounds", "status"))
        for _, trials in sorted(groups.items()):
            good = [row for row in trials if row["verified"]]
            head = [trials[0][field] for field in ("case", "partition", "method", "tool", "file_count", "input_bytes")]
            if len(good) != len(trials):
                writer.writerow((*head, *[""] * 8, len(trials), len(good), "incomplete"))
                continue
            sizes = [row["archive_bytes"] for row in good]
            writer.writerow((*head, statistics.median_low(sizes), min(sizes), max(sizes),
                             statistics.median(row["create_ns"] for row in good),
                             statistics.median(row["restore_ns"] for row in good),
                             min(row["matching_file_mtimes"] for row in good),
                             good[0]["directory_count"],
                             min(row["matching_directory_mtimes"] for row in good),
                             len(trials), len(good), "ok"))


def bench(args, outputs):
    process = psutil.Process()
    prior = process.cpu_affinity()
    if args.core not in prior:
        raise SystemExit("logical CPU is outside the process affinity")
    process.cpu_affinity([args.core])
    try:
        binary = {name: path.resolve(strict=True) for name, path in
                  (("zipwiz", args.zipwiz), ("7zip", args.sevenzip), ("bsdtar", args.tar))}
        tools = view_tools(binary)
        if args.expect_zipwiz_sha256 and args.expect_zipwiz_sha256.lower() != tools["zipwiz"]["binary_sha256"]:
            raise ValueError("ZipWiz executable differs from the requested SHA-256")
        input_root = args.fixtures.resolve(strict=True)
        manifest_path = args.manifest.resolve(strict=True)
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        fixtures = manifest["fixtures"]
        if set(fixtures) != set(CASES) or manifest["mtime_unix_seconds"] != FIXED_MTIME:
            raise ValueError("expected the four frozen product fixtures")
        for case in CASES:
            digest, mtime_count, dirs, dir_mtime_count = verify_restore(
                input_root / case, fixtures[case], include_outer_dir=fixtures[case]["file_count"] > 1
            )
            if (digest != EXPECTED_TREES[case] or mtime_count != fixtures[case]["file_count"]
                    or dirs != dir_mtime_count):
                raise ValueError(f"{case} source data or mtimes differ from the frozen fixture")
        recipes = list(profiles())
        jobs = [(case, recipe) for case in CASES for recipe in recipes]
        with tempfile.TemporaryDirectory(prefix="zipwiz-product-bench-") as dirname:
            workspace = Path(dirname)
            smoke_zipwiz(binary["zipwiz"], workspace)
            json_output(outputs["fixtures"], {
                "manifest_sha256": file_hash(manifest_path),
                "mtime_unix_seconds": FIXED_MTIME,
                "fixtures": {
                    case: {key: value for key, value in info.items() if key != "files"}
                    for case, info in fixtures.items()
                },
            })
            json_output(outputs["host"], {
                "protocol": PROTOCOL, "platform": platform.platform(), "architecture": platform.machine(),
                "processor": platform.processor(), "python": platform.python_version(),
                "psutil": psutil.__version__, "affinity_logical_cpu": args.core,
                "physical_cores": psutil.cpu_count(logical=False), "logical_cores": psutil.cpu_count(),
                "build_label": args.build_label, "warmups": 1, "rounds": args.rounds, "seed": SEED,
                "timeout_seconds_per_command": args.timeout, "tools": tools,
                "profiles": [vars(recipe) for recipe in recipes],
                "native_magic_hex": MAGIC.hex(), "normal_absolute_file_and_directory_smoke": "passed with mtimes",
                "build_processes_observed_before_trials": build_activity(),
            })
            failures = 0
            groups = defaultdict(list)
            rng = random.Random(SEED)
            with outputs["raw"].open("x", encoding="utf-8", newline="") as sink:
                writer = csv.DictWriter(sink, fieldnames=FIELDS)
                writer.writeheader()
                for round_id in range(args.rounds + 1):
                    phase = "warmup" if round_id == 0 else "measured"
                    rng.shuffle(jobs)
                    for position, (case, recipe) in enumerate(jobs, 1):
                        expected = fixtures[case]
                        with tempfile.TemporaryDirectory(dir=workspace) as work:
                            metrics = sample(recipe, input_root / case, expected, binary[recipe.tool],
                                             Path(work), timeout=args.timeout)
                        row = {
                            "case": case, "partition": expected["source"]["partition"], "method": recipe.id,
                            "tool": recipe.tool, "phase": phase, "round": round_id, "position": position,
                            "file_count": expected["file_count"], "input_bytes": expected["raw_bytes"],
                            "input_tree_sha256": expected["path_order_tree_sha256"], **metrics,
                        }
                        writer.writerow(row)
                        sink.flush()
                        if phase == "measured":
                            groups[case, recipe.id].append(row)
                        failures += not row["verified"]
                    print(f"{phase} round {round_id} finished, {failures} failures", flush=True)
            summarize(outputs["summary"], groups)
            print(f"{len(jobs) * (args.rounds + 1)} trials finished, {failures} failures", flush=True)
    finally:
        process.cpu_affinity(prior)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--zwz", "--zipwiz", dest="zipwiz", metavar="ZWZ", type=Path, required=True,
                        help="shipped zwz executable or historic zipwiz benchmark binary")
    for name in ("sevenzip", "tar", "fixtures", "manifest", "out"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--build-label", required=True, help="published tag or explicit build identification")
    parser.add_argument("--expect-zwz-sha256", "--expect-zipwiz-sha256",
                        dest="expect_zipwiz_sha256", metavar="SHA256")
    parser.add_argument("--core", type=int, default=2)
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--timeout", type=int, default=60)
    args = parser.parse_args()
    if args.rounds < 1 or args.timeout < 1:
        parser.error("rounds and timeout must be positive")
    outputs = {key: Path(str(args.out) + suffix) for key, suffix in
               (("raw", ".csv"), ("summary", "-summary.csv"), ("host", "-host.json"),
                ("fixtures", "-fixtures.json"))}
    if any(path.exists() for path in outputs.values()):
        parser.error("output already exists, choose a new receipt prefix")
    bench(args, outputs)


if __name__ == "__main__":
    main()

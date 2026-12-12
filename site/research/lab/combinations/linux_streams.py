"""Measure distinct Linux compression executables on canonical ZipWiz streams."""

import argparse
import csv
from dataclasses import asdict, dataclass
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

from stock_profiles import RAW_FIELDS, TAR_MODE, TAR_MTIME, sha256, tar_fixture, verify_tree
from stock_profiles import write_json, write_summary


@dataclass(frozen=True)
class Tool:
    package: str | None
    executable: str
    version_args: tuple[str, ...] = ("--version",)


TOOLS = {
    "gzip": Tool("gzip", "gzip"),
    "pigz": Tool("pigz", "pigz"),
    "bzip2": Tool("bzip2", "bzip2", ("--version",)),
    "pbzip2": Tool("pbzip2", "pbzip2", ("-V",)),
    "lbzip2": Tool("lbzip2", "lbzip2"),
    "xz": Tool("xz-utils", "xz"),
    "pixz": Tool("pixz", "pixz", ("-h",)),
    "lzip": Tool("lzip", "lzip.lzip"),
    "plzip": Tool("plzip", "lzip.plzip"),
    "pdlzip": Tool("pdlzip", "lzip.pdlzip"),
    "lzop": Tool("lzop", "lzop", ("-V",)),
    "ncompress": Tool("ncompress", "compress", ("-V",)),
    "lz4": Tool("lz4", "lz4"),
    "zstd": Tool("zstd", "zstd"),
    "brotli": Tool("brotli", "brotli"),
    "lzma-sdk": Tool("lzma-alone", "lzma_alone", ("-h",)),
    "zopfli": Tool("zopfli", "zopfli", ("-h",)),
    "lzfse": Tool("lzfse", "lzfse", ("-h",)),
    "lrzip": Tool("lrzip", "lrzip", ("-V",)),
    "rzip": Tool("rzip", "rzip", ("-V",)),
    "libdeflate": Tool("libdeflate-tools", "libdeflate-gzip", ("--version",)),
    "advancecomp": Tool("advancecomp", "advdef", ("-V",)),
    "snappy-tools": Tool("snappy-tools", "snappy", ("-h",)),
    "snzip": Tool(None, "snzip", ("-h",)),
    "lzham": Tool(None, "lzhamtest", ("-",)),
}


@dataclass(frozen=True)
class Step:
    tool: str
    args: tuple[str, ...]
    stdout: bool = False
    stdin: bool = False


@dataclass(frozen=True)
class Profile:
    id: str
    tool: str
    suffix: str
    encode: tuple[Step, ...]
    decode: tuple[Step, ...]


def stream(tool, args, *, stdin=False):
    return Step(tool, args, stdout=True, stdin=stdin)


def stdout_profile(tool, label, suffix, encode, decode=("-dc", "{input}")):
    return Profile(label, tool, suffix, (stream(tool, encode),), (stream(tool, decode),))


def profiles():
    yield stdout_profile("gzip", "gzip-6", ".gz", ("-n", "-6", "-c", "{input}"))
    yield stdout_profile("pigz", "pigz-6-p1", ".gz", ("-p", "1", "-n", "-6", "-c", "{input}"),
                         ("-p", "1", "-dc", "{input}"))
    yield stdout_profile("bzip2", "bzip2-9", ".bz2", ("-9", "-c", "{input}"))
    for tool in ("pbzip2", "lbzip2"):
        threads = ("-p1",) if tool == "pbzip2" else ("-n", "1")
        yield stdout_profile(tool, f"{tool}-9-t1", ".bz2",
                             (*threads, "-9", "-c", "{input}"), (*threads, "-dc", "{input}"))
    yield stdout_profile("xz", "xz-6-t1", ".xz", ("-T1", "-6", "-c", "{input}"),
                         ("-T1", "-dc", "{input}"))
    yield Profile("pixz-6-p1", "pixz", ".xz",
                  (Step("pixz", ("-t", "-k", "-6", "-p", "1", "{input}", "{output}")),),
                  (Step("pixz", ("-t", "-k", "-d", "-p", "1", "{input}", "{output}")),))
    for tool in ("lzip", "plzip", "pdlzip"):
        threads = ("-n", "1") if tool == "plzip" else ()
        yield stdout_profile(tool, f"{tool}-6", ".lz",
                             (*threads, "-6", "-c", "{input}"), (*threads, "-dc", "{input}"))
    yield Profile("lzop-1", "lzop", ".lzo",
                  (stream("lzop", ("-q", "-1", "-c"), stdin=True),),
                  (stream("lzop", ("-q", "-dc", "{input}")),))
    yield stdout_profile("ncompress", "ncompress-16", ".Z", ("-f", "-b", "16", "-c", "{input}"))
    for level in (1, 9):
        yield stdout_profile("lz4", f"lz4-{level}", ".lz4",
                             ("-q", "-z", f"-{level}", "-c", "{input}"),
                             ("-q", "-d", "-c", "{input}"))
    for level in (1, 6):
        yield stdout_profile("zstd", f"zstd-{level}", ".zst",
                             ("-q", "--single-thread", f"-{level}", "-c", "{input}"),
                             ("-q", "--single-thread", "-d", "-c", "{input}"))
    yield Profile("brotli-6", "brotli", ".br",
                  (Step("brotli", ("-k", "-n", "-q", "6", "-o", "{output}", "{input}")),),
                  (Step("brotli", ("-k", "-n", "-d", "-o", "{output}", "{input}")),))
    yield Profile("lzma-sdk-d23-mt1", "lzma-sdk", ".lzma",
                  (Step("lzma-sdk", ("e", "{input}", "{output}", "-d23", "-mt1")),),
                  (Step("lzma-sdk", ("d", "{input}", "{output}")),))
    yield Profile("zopfli-i1", "zopfli", ".gz",
                  (stream("zopfli", ("--gzip", "--i1", "-c", "{input}")),),
                  (stream("gzip", ("-dc", "{input}")),))
    yield Profile("lzfse-default", "lzfse", ".lzfse",
                  (Step("lzfse", ("-encode", "-i", "{input}", "-o", "{output}")),),
                  (Step("lzfse", ("-decode", "-i", "{input}", "-o", "{output}")),))
    yield Profile("lrzip-lzma-7-p1", "lrzip", ".lrz",
                  (Step("lrzip", ("-Q", "-p", "1", "--lzma", "-L", "7", "-o", "{output}", "{input}")),),
                  (Step("lrzip", ("-Q", "-p", "1", "-d", "-o", "{output}", "{input}")),))
    yield Profile("rzip-6", "rzip", ".rz",
                  (Step("rzip", ("-6", "-k", "-o", "{output}", "{input}")),),
                  (Step("rzip", ("-d", "-k", "-o", "{output}", "{input}")),))
    yield stdout_profile("libdeflate", "libdeflate-6", ".gz", ("-6", "-c", "{input}"))
    yield Profile("snappy-tools-default", "snappy-tools", ".sz",
                  (stream("snappy-tools", (), stdin=True),),
                  (stream("snappy-tools", ("-d",), stdin=True),))
    yield Profile("snzip-framing", "snzip", ".sz",
                  (stream("snzip", (), stdin=True),),
                  (stream("snzip", ("-d",), stdin=True),))
    yield Profile("lzham-d23-m2-t0", "lzham", ".lzham",
                  (Step("lzham", ("-d23", "-m2", "-t0", "c", "{input}", "{output}")),),
                  (Step("lzham", ("-t0", "d", "{input}", "{output}")),))
    yield Profile("advancecomp-2", "advancecomp", ".gz",
                  (stream("gzip", ("-n", "-1", "-c", "{input}")),
                   Step("advancecomp", ("-q", "-z", "-2", "-f", "{output}"))),
                  (stream("gzip", ("-dc", "{input}")),))


def package_receipts(directory):
    receipts = {}
    for path in sorted(directory.glob("*.deb")):
        fields = subprocess.check_output(
            ["dpkg-deb", "-f", path, "Package", "Version", "Architecture", "Homepage"],
            text=True,
        )
        metadata = {k: v for line in fields.splitlines()
                    if ": " in line for k, v in [line.split(": ", 1)]}
        name, version = metadata["Package"], metadata["Version"]
        digest = sha256(path)
        cache = subprocess.check_output(["apt-cache", "show", f"{name}={version}"], text=True)
        suffix = None
        for record in cache.split("\n\n"):
            if f"\nSHA256: {digest}\n" in f"\n{record}\n":
                suffix = next((line[10:] for line in record.splitlines()
                               if line.startswith("Filename: ")), None)
                break
        if suffix is None:
            raise ValueError(f"{name} {version} does not match local APT package metadata")
        receipts[name] = {
            "version": version, "architecture": metadata["Architecture"],
            "upstream": metadata.get("Homepage"), "asset": path.name, "asset_sha256": digest,
            "package_reference": f"https://packages.ubuntu.com/noble/{name}",
            "archive_path": suffix,
        }
    return receipts


def select_cases(sources, requested, reference, workspace):
    inputs, metadata = {}, {}
    for root, manifest in sources:
        manifest_data = Path(manifest).read_bytes()
        for case in json.loads(manifest_data)["cases"]:
            name = case["name"]
            if name not in requested:
                continue
            if name in inputs or Path(name).name != name or name in {".", ".."}:
                raise ValueError(f"duplicate or invalid case {name!r}")
            directory = Path(root) / name
            verify_tree(directory, case)
            if case["file_count"] == 1:
                item, = case["files"]
                source = workspace / f"{name}.raw"
                shutil.copyfile(directory / item["path"], source)
                expected_hash, kind = item["sha256"], "raw"
            else:
                source = workspace / f"{name}.tar"
                tar_fixture(directory, case, source)
                expected_hash, kind = reference[name]["stream_sha256"], "pax-tar"
            os.utime(source, (TAR_MTIME, TAR_MTIME))
            digest = sha256(source)
            if digest != expected_hash:
                raise ValueError(f"{name} canonical stream SHA-256 differs")
            inputs[name] = source
            metadata[name] = {
                "format": kind, "file_count": case["file_count"], "input_bytes": case["raw_bytes"],
                "input_sha256": case["path_order_tree_sha256"], "stream_bytes": source.stat().st_size,
                "stream_sha256": digest, "manifest_name": Path(manifest).name,
                "manifest_sha256": hashlib.sha256(manifest_data).hexdigest(),
            }
            if name in reference and metadata[name] != reference[name]:
                raise ValueError(f"{name} stream receipt differs from Windows stock lane")
    if set(inputs) != requested:
        raise ValueError(f"fixtures missing: {sorted(requested - set(inputs))}")
    return inputs, metadata


def command_version(executable, flags, env, workspace):
    completed = subprocess.run([executable, *flags], cwd=workspace, env=env,
                               stdin=subprocess.DEVNULL, capture_output=True, timeout=5)
    lines = (completed.stdout + completed.stderr).decode("utf-8", errors="replace").strip()
    return "\n".join(lines.replace(str(executable), executable.name).splitlines()[:5])


def time_steps(steps, executables, source, target, env, workspace, timeout):
    start = time.perf_counter_ns()
    deadline = start + timeout * 1_000_000_000
    for step in steps:
        command = [executables[step.tool],
                   *(arg.format(input=source, output=target) for arg in step.args)]
        with (source.open("rb") if step.stdin else open(os.devnull, "rb")) as source_fd:
            with (target.open("wb") if step.stdout else open(os.devnull, "wb")) as target_fd:
                remaining = (deadline - time.perf_counter_ns()) / 1e9
                try:
                    result = subprocess.run(command, cwd=workspace, env=env, stdin=source_fd,
                                            stdout=target_fd, stderr=subprocess.PIPE,
                                            timeout=max(remaining, 0))
                except subprocess.TimeoutExpired:
                    return (time.perf_counter_ns() - start) / 1e6, "timeout", f"exceeded {timeout}s cap"
        if result.returncode:
            diagnostic = result.stderr.decode("utf-8", errors="replace").strip()
            for path, replacement in ((source, "{input}"), (target, "{output}"),
                                      (workspace, "{workspace}"), (command[0], step.tool)):
                diagnostic = diagnostic.replace(str(path), replacement)
            return ((time.perf_counter_ns() - start) / 1e6, "error",
                    f"{step.tool} exit {result.returncode}: {diagnostic[-600:]}")
    elapsed = (time.perf_counter_ns() - start) / 1e6
    if not target.is_file() or target.stat().st_size == 0:
        return elapsed, "error", "output file missing or empty"
    return elapsed, "ok", ""


def exact_restore(source, restored, expected_hash):
    digest = hashlib.sha256()
    with source.open("rb") as original, restored.open("rb") as recovered:
        while True:
            left, right = original.read(1024 * 1024), recovered.read(1024 * 1024)
            if left != right:
                return False
            if not right:
                return digest.hexdigest() == expected_hash
            digest.update(right)


def measure(profile, executables, source, expected, workspace, env, timeout):
    encoded = workspace / f"encoded{profile.suffix}"
    decoded = workspace / "restored.raw"
    result = {"verified": 0}
    try:
        elapsed, status, error = time_steps(profile.encode, executables, source, encoded,
                                            env, workspace, timeout)
        result["encode_ms"] = elapsed
        if status != "ok":
            return dict(result, status="encode-" + status, error=error)
        result.update(encoded_bytes=encoded.stat().st_size, encoded_sha256=sha256(encoded))
        elapsed, status, error = time_steps(profile.decode, executables, encoded, decoded,
                                            env, workspace, timeout)
        result["decode_ms"] = elapsed
        if status != "ok":
            return dict(result, status="decode-" + status, error=error)
        if not exact_restore(source, decoded, expected["stream_sha256"]):
            return dict(result, status="verify-error", error="decoded bytes or SHA-256 differ")
        return dict(result, verified=1, status="ok")
    finally:
        encoded.unlink(missing_ok=True)
        decoded.unlink(missing_ok=True)


def linux_cpu(cpu):
    for record in Path("/proc/cpuinfo").read_text().split("\n\n"):
        fields = dict(tuple(part.strip() for part in line.split(":", 1))
                      for line in record.splitlines() if ":" in line)
        if fields.get("processor") == str(cpu):
            return {key: fields[key] for key in ("model name", "physical id", "core id")
                    if key in fields}
    return {}


def run(args, output):
    if args.core not in os.sched_getaffinity(0):
        raise SystemExit(f"logical CPU {args.core} is outside this process's affinity")
    original_affinity = sorted(os.sched_getaffinity(0))
    os.sched_setaffinity(0, {args.core})
    prefix = args.prefix.resolve(strict=True)
    env = {key: value for key, value in os.environ.items()
           if not key.upper().startswith(("ZSTD_", "LZ4_", "BROTLI_", "GZIP", "BZIP", "XZ_"))}
    env.update(LD_LIBRARY_PATH=str(prefix / "usr/lib/x86_64-linux-gnu"),
               LRZIP="NOCONFIG", LC_ALL="C", TZ="UTC")
    source_tools = json.loads(args.sources.read_bytes()) if args.sources else {}
    all_profiles = [profile for profile in profiles()
                    if (not args.profile or profile.id in args.profile)
                    and all(TOOLS[step.tool].package is not None or step.tool in source_tools
                            for step in (*profile.encode, *profile.decode))]
    if not all_profiles or (args.profile and {p.id for p in all_profiles} != set(args.profile)):
        raise ValueError("unknown or empty profile selection")
    reference = json.loads(args.reference.read_bytes())["cases"]
    packages = package_receipts(args.packages)
    with tempfile.TemporaryDirectory(prefix="run-", dir=args.scratch) as workdir:
        workspace = Path(workdir)
        env.update(TMPDIR=workdir, TMP=workdir, XDG_CONFIG_HOME=workdir)
        streams, cases = select_cases(args.fixtures, set(args.case), reference, workspace)
        tool_names = {step.tool for profile in all_profiles for step in (*profile.encode, *profile.decode)}
        executables = {name: prefix / "usr/bin" / TOOLS[name].executable for name in sorted(tool_names)}
        tools = {}
        for name, executable in executables.items():
            package = TOOLS[name].package
            binary_hash = sha256(executable)
            if package is None:
                origin = source_tools[name]
                if origin["binary_sha256"] != binary_hash:
                    raise ValueError(f"{name} binary SHA-256 differs from the source build receipt")
            else:
                origin = dict(packages[package], package_version=packages[package]["version"])
            tools[name] = dict(origin, package=package, binary_member=TOOLS[name].executable,
                               binary_sha256=binary_hash,
                               version=command_version(executable, TOOLS[name].version_args, env, workspace))
        observed_hashes = {(case, profile.id): set() for case in cases for profile in all_profiles}
        measured = {(case, profile.id): [] for case in sorted(cases) for profile in all_profiles}
        write_json(output["inputs"], {
            "cases": cases, "tar": {"format": "pax", "encoding": "utf-8", "mtime": TAR_MTIME,
                                    "uid": 0, "gid": 0, "mode_octal": format(TAR_MODE, "04o"),
                                    "directory_headers": False},
        })
        write_json(output["host"], {
            "platform": platform.platform(), "distribution": platform.freedesktop_os_release()["PRETTY_NAME"],
            "architecture": platform.machine(), "python": platform.python_version(),
            "affinity_logical_cpu": args.core, "available_logical_cpus": original_affinity,
            "processor": linux_cpu(args.core), "seed": args.seed, "rounds": args.rounds,
            "warmups": args.warmups, "timeout_seconds": args.timeout, "tools": tools,
            "packages": packages, "profiles": [asdict(profile) for profile in all_profiles],
            "storage": "WSL native filesystem; warm cache; no fsync; no simultaneous lane subprocesses",
            "host_contention": "Shared Windows host; WSL logical CPU pin is not physical-core reservation",
        })
        rng = random.Random(args.seed)
        failures = count = 0
        with output["raw"].open("x", encoding="utf-8", newline="") as sink:
            writer = csv.DictWriter(sink, fieldnames=RAW_FIELDS)
            writer.writeheader()
            for phase, rounds in (("warmup", range(1 - args.warmups, 1)),
                                  ("measured", range(1, args.rounds + 1))):
                for repetition in rounds:
                    jobs = [(case, profile) for case in sorted(cases) for profile in all_profiles]
                    rng.shuffle(jobs)
                    for position, (case, profile) in enumerate(jobs, 1):
                        info = cases[case]
                        metrics = measure(profile, executables, streams[case], info, workspace, env, args.timeout)
                        if metrics["verified"]:
                            observed_hashes[case, profile.id].add(metrics["encoded_sha256"])
                        row = {
                            "case": case, "profile": profile.id, "tool": profile.tool, "phase": phase,
                            "round": repetition, "position": position,
                            **{key: info[key] for key in ("input_bytes", "stream_bytes",
                                                          "input_sha256", "stream_sha256")},
                            "encode_args": json.dumps([asdict(step) for step in profile.encode]),
                            "decode_args": json.dumps([asdict(step) for step in profile.decode]), **metrics,
                        }
                        writer.writerow(row)
                        sink.flush()
                        if phase == "measured":
                            measured[case, profile.id].append(row)
                        failures += not row["verified"]
                        count += 1
                        if not row["verified"]:
                            print(case, profile.id, row["status"], row.get("error", ""), flush=True)
                    print(f"{phase} round {repetition} complete ({count} rows, {failures} failures)", flush=True)
        write_summary(output["summary"], measured)
        changed = [(case, profile) for (case, profile), hashes in observed_hashes.items() if len(hashes) > 1]
        write_json(output["checks"], {"rows": count, "failed_rows": failures,
                                      "encoded_hash_varies": [list(item) for item in changed]})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prefix", type=Path, required=True, help="directory with extracted DEBs")
    parser.add_argument("--packages", type=Path, required=True, help="original downloaded DEBs")
    parser.add_argument("--scratch", type=Path, required=True, help="native Linux temporary directory")
    parser.add_argument("--sources", type=Path, help="verified optional source-built program receipts")
    parser.add_argument("--fixtures", action="append", nargs=2, metavar=("ROOT", "MANIFEST"), required=True)
    parser.add_argument("--reference", type=Path, required=True, help="stock-profiles-inputs.json")
    parser.add_argument("--case", action="append", required=True)
    parser.add_argument("--profile", action="append")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--core", type=int, default=0)
    parser.add_argument("--seed", type=int, default=69109)
    parser.add_argument("--warmups", type=int, default=1)
    parser.add_argument("--rounds", type=int, default=2)
    parser.add_argument("--timeout", type=int, default=45)
    args = parser.parse_args()
    if args.warmups < 0 or args.rounds < 1 or args.timeout < 1:
        parser.error("require positive rounds and timeout, and nonnegative warmups")
    output = {key: Path(str(args.output) + suffix) for key, suffix in
              (("raw", ".csv"), ("summary", "-summary.csv"), ("host", "-host.json"),
               ("inputs", "-inputs.json"), ("checks", "-checks.json"))}
    if any(path.exists() for path in output.values()):
        parser.error("output already exists, choose a new prefix")
    run(args, output)


if __name__ == "__main__":
    main()

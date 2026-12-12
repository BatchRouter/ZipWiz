"""Compare the official RAR5 CLI, 7-Zip, and ZipWiz in matched disk workflows."""

import argparse
import base64
import csv
from datetime import datetime, timezone
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import random
from statistics import median
import subprocess
import tempfile
import time

import psutil

from rivals import file_hash, tree


PACKAGES = {
    "installer_sha256": "8ff0daf3ed564cc743c0e23ff2e253997ffc74460f9673f0b6dd037b2db4ce7b",
    "rar_sha256": "f561764bc3e9ed208744321a89a819b562edeaf06e203c02a06976121fda1991",
    "license_sha256": "9fc8aa33ccafa04c1ce4c0a61047b341297d720adab1b77f67b5fe59f43bb59f",
    "sevenzip_sha256": "dd3757f31c97e33776f2590317d4fb12f2da075db3dbb1e3f94d0f2a01d84ffa",
    "lab_sha256": "9544b34737bdcff2cfcbff9f8b6bbd024d759d4195e03d0fb8ef5543b2ef8701",
}
PROFILES = {
    "rar5-fast": ("rar", "RAR5", ("-m1",)),
    "rar5-normal": ("rar", "RAR5", ("-m3",)),
    "rar5-solid-best": ("rar", "RAR5", ("-m5", "-s", "-md32m")),
    "7z-lzma2-5": ("sevenzip", "7z", ("-t7z", "-m0=LZMA2", "-mx=5", "-ms=on")),
    "7z-zip-deflate5": ("sevenzip", "ZIP", ("-tzip", "-m0=Deflate", "-mx=5")),
    "lab/path-solid-zstd3": ("lab", "ZWLAB", ("path-solid-zstd3",)),
}
EXTENSIONS = {"RAR5": "rar", "7z": "7z", "ZIP": "zip", "ZWLAB": "zwl"}
MAGIC = {"RAR5": b"Rar!\x1a\x07\x01\x00", "7z": b"7z\xbc\xaf\x27\x1c", "ZIP": b"PK\x03\x04", "ZWLAB": b"ZWLAB\x00\x01\x00"}
RAR_CREATE = ("-cfg-", "-idq", "-ma5", "-mt1", "-r", "-ep1", "-ed", "-tsm1", "-tsa-", "-tsc-")
RAR_EXTRACT = ("-cfg-", "-idq", "-mt1", "-o-")
SEVEN_CREATE = ("-mmt=1", "-mtm=on", "-mtc=off", "-mta=off", "-bd", "-bb0")
SEVEN_EXTRACT = ("-mmt=1", "-bd", "-bb0")
RAW_FIELDS = ("phase", "round", "position", "case", "method", "files", "input_bytes",
              "archive_bytes", "pack_ns", "restore_ns", "archive_sha256", "verified")
SUMMARY_FIELDS = ("case", "method", "archive_bytes", "pack_ms", "restore_ms", "pack_mib_s", "restore_mib_s",
                  "pack_min_ms", "pack_max_ms", "restore_min_ms", "restore_max_ms", "distinct_sha256",
                  "archive_sha256", "measured_rounds", "verified")


def signature(path):
    script = (
        "$sig = Get-AuthenticodeSignature -LiteralPath $env:ZIPWIZ_RAR_SIGNED_PATH; "
        "[pscustomobject]@{status=$sig.Status.ToString(); signer=$sig.SignerCertificate.Subject; "
        "thumbprint=$sig.SignerCertificate.Thumbprint} | ConvertTo-Json -Compress"
    )
    encoded = base64.b64encode(script.encode("utf-16-le")).decode("ascii")
    environment = {**os.environ, "ZIPWIZ_RAR_SIGNED_PATH": str(path)}
    # Windows PowerShell must load its own Security module when launched from pwsh.
    environment.pop("PSMODULEPATH", None)
    result = subprocess.run(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-EncodedCommand", encoded],
        env=environment, capture_output=True, timeout=30,
    )
    if result.returncode:
        raise RuntimeError(f"Authenticode check failed for {path.name}: {result.stderr.decode(errors='replace')}")
    info = json.loads(result.stdout)
    if info["status"] != "Valid" or "CN=win.rar GmbH," not in info["signer"]:
        raise ValueError(f"{path.name}: expected a valid Authenticode signature from win.rar GmbH")
    return info


def verify_tools(args):
    paths = {
        "installer_sha256": args.installer,
        "rar_sha256": args.rar,
        "license_sha256": args.rar.with_name("License.txt"),
        "sevenzip_sha256": args.sevenzip,
        "lab_sha256": args.lab,
    }
    hashes = {name: file_hash(path) for name, path in paths.items()}
    if hashes != PACKAGES:
        raise ValueError("tool, installer or WinRAR licence bytes differ from the run pins")
    signatures = {name: signature(path) for name, path in (("installer", args.installer), ("rar", args.rar))}
    banner = subprocess.run([args.rar, "-?"], cwd=args.rar.parent, capture_output=True, timeout=30)
    text = banner.stdout.decode("ascii", errors="replace")
    if "RAR 7.23 x64" not in text or "Trial version" not in text or "expired" in text.lower():
        raise ValueError("expected the current vendor RAR 7.23 trial without an expiration notice")
    return hashes, signatures


def load_cases(inputs):
    cases = {}
    manifest_hashes = {}
    for root, path in inputs:
        root = root.resolve(strict=True)
        contents = path.read_bytes()
        manifest_hashes[path.name] = manifest_hashes.get(path.name, []) + [hashlib.sha256(contents).hexdigest()]
        for case in json.loads(contents)["cases"]:
            name = case["name"]
            source = root / name
            if not source.is_dir() or name in cases:
                raise ValueError(f"missing or repeated input case {name!r}")
            cases[name] = (source, case)
    return cases, manifest_hashes


def commands(profile, args, source, archive, restored):
    binary, fmt, flags = PROFILES[profile]
    if binary == "rar":
        return (
            [args.rar, "a", *RAR_CREATE, *flags, archive, "*"],
            [args.rar, "x", *RAR_EXTRACT, archive, str(restored) + os.sep],
        )
    if binary == "sevenzip":
        return (
            [args.sevenzip, "a", *flags, *SEVEN_CREATE, archive, "."],
            [args.sevenzip, "x", *SEVEN_EXTRACT, "-o" + str(restored), archive],
        )
    return (
        [args.lab, "create", *flags, source, archive],
        [args.lab, "extract", archive, restored],
    )


def timed(argv, cwd):
    start = time.perf_counter_ns()
    run = subprocess.run(argv, cwd=cwd, capture_output=True, timeout=240, stdin=subprocess.DEVNULL)
    elapsed = time.perf_counter_ns() - start
    if run.returncode:
        message = (run.stdout + run.stderr).decode(errors="replace").strip()
        raise RuntimeError(f"{Path(argv[0]).name} {argv[1]} exited {run.returncode}: {message[-2000:]}")
    return elapsed


def run_case(args, scratch, name, source, fixture, rng):
    expected = {entry["path"]: (entry["bytes"], entry["sha256"]) for entry in fixture["files"]}
    if tree(source) != expected or len(expected) != fixture["file_count"]:
        raise ValueError(f"{name}: source tree differs from the declared fixture manifest")
    if any((source / relative).stat().st_mtime != 1577836800 for relative in expected):
        raise ValueError(f"{name}: source tree mtime differs from corpus normalisation")
    if sum(length for length, _ in expected.values()) != fixture["raw_bytes"]:
        raise ValueError(f"{name}: source byte count differs from the declared fixture manifest")
    rows = []
    for round_index in range(args.rounds + 1):
        order = list(PROFILES)
        rng.shuffle(order)
        for position, profile in enumerate(order, 1):
            tool, fmt, _ = PROFILES[profile]
            with tempfile.TemporaryDirectory(dir=scratch) as fresh:
                work = Path(fresh)
                archive = work / ("sample." + EXTENSIONS[fmt])
                restored = work / "restored"
                if tool != "lab":
                    restored.mkdir()
                create, extract = commands(profile, args, source, archive, restored)
                pack_ns = timed(create, source)
                with archive.open("rb") as stream:
                    if stream.read(len(MAGIC[fmt])) != MAGIC[fmt]:
                        raise ValueError(f"{name}/{profile}: unexpected output archive signature")
                restore_ns = timed(extract, source)
                if tree(restored) != expected:
                    raise ValueError(f"{name}/{profile}: restored file paths, sizes or SHA-256 differ from source")
                row = ("warmup" if round_index == 0 else "measure", round_index, position,
                       name, profile, len(expected), fixture["raw_bytes"], archive.stat().st_size,
                       pack_ns, restore_ns, file_hash(archive), 1)
                rows.append(dict(zip(RAW_FIELDS, row)))
    return rows


def summarize(rows):
    summaries = []
    for profile in PROFILES:
        samples = [row for row in rows if row["method"] == profile]
        sizes = {row["archive_bytes"] for row in samples}
        if len(sizes) != 1:
            raise ValueError(f"{samples[0]['case']}/{profile}: archive size changed between verified rounds")
        measured = [row for row in samples if row["phase"] == "measure"]
        pack_ms = [row["pack_ns"] / 1e6 for row in measured]
        restore_ms = [row["restore_ns"] / 1e6 for row in measured]
        mib = samples[0]["input_bytes"] / (1 << 20)
        hashes = {row["archive_sha256"] for row in samples}
        values = (samples[0]["case"], profile, sizes.pop(), median(pack_ms), median(restore_ms),
                  mib * 1000 / median(pack_ms), mib * 1000 / median(restore_ms),
                  min(pack_ms), max(pack_ms), min(restore_ms), max(restore_ms), len(hashes),
                  next(iter(hashes)) if len(hashes) == 1 else "", len(measured), 1)
        summaries.append(dict(zip(SUMMARY_FIELDS, values)))
    return summaries


def publish(path, text):
    # A reader sees the previous whole fixture set or the next whole fixture set.
    fd, filename = tempfile.mkstemp(prefix=path.name + "-", dir=path.parent)
    try:
        with os.fdopen(fd, "w", encoding="utf-8", newline="") as output:
            output.write(text)
        for attempt in range(10):
            try:
                os.replace(filename, path)
                return
            except PermissionError:
                if attempt == 9:
                    raise
                time.sleep(0.05)
    finally:
        Path(filename).unlink(missing_ok=True)


def publish_csv(path, columns, rows):
    stream = io.StringIO(newline="")
    writer = csv.DictWriter(stream, fieldnames=columns, lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)
    publish(path, stream.getvalue())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", type=Path, action="append", nargs=2, required=True, metavar=("ROOT", "MANIFEST"))
    for name in ("out", "scratch", "rar", "installer", "sevenzip", "lab"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    parser.add_argument("--core", type=int, default=4)
    parser.add_argument("--concurrent-cores", type=int, nargs="*", default=[])
    parser.add_argument("--rounds", type=int, default=2)
    parser.add_argument("--seed", type=int, default=7232606)
    parser.add_argument("--cases", nargs="+")
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("--rounds must be positive")
    for field in ("scratch", "rar", "installer", "sevenzip", "lab"):
        setattr(args, field, getattr(args, field).resolve(strict=True))
    args.out = args.out.resolve()
    summary_path = args.out.with_name(args.out.stem + "-summary.csv")
    host_path = args.out.with_name(args.out.stem + "-host.json")
    if any(path.exists() for path in (args.out, summary_path, host_path)):
        parser.error("output CSVs and host receipt must be new paths")

    packages, signatures = verify_tools(args)
    cases, manifest_hashes = load_cases(args.input)
    names = args.cases or sorted(cases, key=lambda name: (name != "ripgrep", name == "enwik8", name))
    if len(set(names)) != len(names) or not set(names) <= cases.keys():
        parser.error("--cases must name unique approved fixtures")
    meta = {
        "started_utc": datetime.now(timezone.utc).isoformat(),
        "os": platform.platform(),
        "processor": platform.processor(),
        "python": platform.python_version(),
        "psutil": psutil.__version__,
        "logical_cpu_count": psutil.cpu_count(),
        "affinity_logical_cpu": args.core,
        "concurrent_benchmark_cpus_reported_at_start": args.concurrent_cores,
        "rounds": args.rounds,
        "warmups": 1,
        "phase_labels": {"warmup": "warmup", "measurement": "measure"},
        "seed": args.seed,
        "case_order": names,
        "methods": {name: list(PROFILES) for name in names},
        "profiles": {name: {"tool": tool, "format": fmt, "args": list(flags)}
                     for name, (tool, fmt, flags) in PROFILES.items()},
        "common_args": {"rar_create": RAR_CREATE, "rar_extract": RAR_EXTRACT,
                        "sevenzip_create": SEVEN_CREATE, "sevenzip_extract": SEVEN_EXTRACT},
        "tool_versions": {"rar": "7.23.0 x64 trial", "sevenzip": "7-Zip (a) 26.06 x64",
                          "lab": "frozen ZipWiz matrix binary"},
        "exe_sha256": {"rar": packages["rar_sha256"], "7za": packages["sevenzip_sha256"],
                       "lab": packages["lab_sha256"]},
        "winrar_package": {"url": "https://www.rarlab.com/rar/winrar-x64-723.exe",
                           "license": "https://www.rarlab.com/license.htm",
                           "installer_sha256": packages["installer_sha256"],
                           "bundled_license_sha256": packages["license_sha256"], "authenticode": signatures},
        "input_manifest_sha256": manifest_hashes,
        "input_tree_sha256": {name: cases[name][1]["path_order_tree_sha256"] for name in names},
    }
    publish(host_path, json.dumps(meta, indent=2, sort_keys=True) + "\n")
    rows = []
    summaries = []
    publish_csv(args.out, RAW_FIELDS, rows)
    publish_csv(summary_path, SUMMARY_FIELDS, summaries)
    proc = psutil.Process()
    affinity = proc.cpu_affinity()
    proc.cpu_affinity([args.core])
    rng = random.Random(args.seed)
    try:
        for name in names:
            source, fixture = cases[name]
            batch = run_case(args, args.scratch, name, source, fixture, rng)
            results = summarize(batch)
            rows.extend(batch)
            summaries.extend(results)
            publish_csv(args.out, RAW_FIELDS, rows)
            publish_csv(summary_path, SUMMARY_FIELDS, summaries)
            for cell in results:
                print(f"{name} {cell['method']} {cell['archive_bytes']} "
                      f"pack={cell['pack_ms']:.3f} ms restore={cell['restore_ms']:.3f} ms", flush=True)
    finally:
        proc.cpu_affinity(affinity)


if __name__ == "__main__":
    main()

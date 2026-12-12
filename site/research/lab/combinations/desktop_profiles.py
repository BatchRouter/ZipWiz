"""Measure vendor desktop command-line tools and runtime ZIP implementations."""

import argparse
from contextlib import nullcontext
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
from time import perf_counter_ns

import psutil

from rivals import file_hash, tree


CASES = ("ripgrep", "dwd-hamburg", "silesia-dickens")
SEED = 70261882
TIMEOUT = 40
ARCHIVE = "$env:ZIPWIZ_DESKTOP_ARCHIVE"
RESTORE = "$env:ZIPWIZ_DESKTOP_RESTORE"
PS_CREATE = (
    "$ErrorActionPreference='Stop'; "
    "$items=@(Get-ChildItem -LiteralPath . -Force | ForEach-Object {$_.FullName}); "
    f"Compress-Archive -LiteralPath $items -DestinationPath {ARCHIVE} -CompressionLevel Optimal"
)
PS_RESTORE = (
    "$ErrorActionPreference='Stop'; "
    f"Expand-Archive -LiteralPath {ARCHIVE} -DestinationPath {RESTORE}"
)
PS_ARGS = ("-NoLogo", "-NoProfile", "-NonInteractive", "-Command")
COM_ARGS = ("-NoLogo", "-NoProfile", "-NonInteractive", "-STA", "-Command")
COM_INIT = "$ErrorActionPreference='Stop'; $shell=New-Object -ComObject Shell.Application; "
COM_PACK = COM_INIT + f"""
    $folder=$shell.NameSpace({ARCHIVE}); if ($null -eq $folder) {{ throw 'ZIP namespace unavailable' }}
    $folder.CopyHere($shell.NameSpace((Get-Location).Path).Items(), 1044)
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $stop=[DateTime]::UtcNow.AddSeconds(25)
    do {{
        $ready=$false
        try {{
            $zip=[System.IO.Compression.ZipFile]::OpenRead({ARCHIVE})
            try {{
                $files=@($zip.Entries | Where-Object Name)
                $ready=$files.Count -eq [int]$env:ZIPWIZ_DESKTOP_FILE_COUNT -and
                    ($files | Measure-Object -Property Length -Sum).Sum -eq [long]$env:ZIPWIZ_DESKTOP_BYTES
            }} finally {{ $zip.Dispose() }}
        }} catch {{ }}
        if (!$ready) {{ Start-Sleep -Milliseconds 25 }}
    }} until ($ready -or [DateTime]::UtcNow -gt $stop)
    if (!$ready) {{ throw 'ZIP write did not finish' }}
    if (!(Get-Process -Id $PID).Modules.Where({{$_.ModuleName -eq 'zipfldr.dll'}})) {{ throw 'zipfldr.dll not loaded in host' }}
"""
COM_RESTORE = COM_INIT + f"""
    $folder=$shell.NameSpace({ARCHIVE}); if ($null -eq $folder) {{ throw 'ZIP namespace unavailable' }}
    $shell.NameSpace({RESTORE}).CopyHere($folder.Items(), 1044)
    $stop=[DateTime]::UtcNow.AddSeconds(25)
    do {{
        $files=@(Get-ChildItem -LiteralPath {RESTORE} -Force -Recurse -File)
        $ready=$files.Count -eq [int]$env:ZIPWIZ_DESKTOP_FILE_COUNT -and
             ($files | Measure-Object -Property Length -Sum).Sum -eq [long]$env:ZIPWIZ_DESKTOP_BYTES
        if ($ready) {{
            foreach ($file in $files) {{
                try {{
                    $read=[System.IO.File]::Open($file.FullName, 'Open', 'Read', 'Read')
                    $read.Dispose()
                }} catch {{ $ready=$false; break }}
            }}
        }}
        if (!$ready) {{ Start-Sleep -Milliseconds 25 }}
    }} until ($ready -or [DateTime]::UtcNow -gt $stop)
    if (!$ready) {{ throw 'ZIP restore did not finish' }}
"""
SEVEN_ARGS = ("-mmt=1", "-bd", "-bb0")

TOOLS = {
    "nanazip": (
        "NanaZip", "7.0.1882.0 portable x64 (console banner 2610.2)",
        "nanazip/x64/NanaZip.Universal.Console.exe",
        "06070ca08b3d10e760e8e394a1b6c8ad751aff89f759227ec111b878c12db139",
        "NanaZip_7.0.1882.0_Binaries.zip",
        "https://github.com/M2Team/NanaZip/releases/download/7.0.1882.0/NanaZip_7.0.1882.0_Binaries.zip",
        "19d98f24697f6115fc6e788cdf675e52b4b35be9916f91457a76dd32ef00e53a",
    ),
    "pea": (
        "PeaZip", "11.5.0 portable x64, Pea 1.35 native PEA kernel",
        "peazip/peazip_portable-11.5.0.WIN64/pea.exe",
        "6760f3d76018b924e73bb9c6f69bc667de677e230602c15f7f9ddafac37631cc",
        "peazip_portable-11.5.0.WIN64.zip",
        "https://github.com/peazip/PeaZip/releases/download/11.5.0/peazip_portable-11.5.0.WIN64.zip",
        "b9e438e3c1b252a57407fce4abc08d3b398b25c4ad8825fd09867ba9967d5c20",
    ),
    "bandizip": (
        "Bandizip", "8.0 Standard x64 (file 8.0.0.1; console banner 8.0 Beta)",
        "bandizip8/bz.x64.exe",
        "e6e53cf4028b86fa213ecb7cbb8ec7d2d5dd7dfc416aa0240910ceca88fb89f0",
        "bandizip-8-official.exe", "https://bandisoft.app/bandizip/BANDIZIP-SETUP-STD-X64.EXE?20261210191952",
        "e64f80763d4d24329d7e2f234388e9aa23e7c10409a5eaaf6f0046df3c313043",
    ),
    "jar": (
        "JDK jar", "Eclipse Temurin 21.0.13.1+2 x64",
        "jdk/jdk-21.0.13.1+2/bin/jar.exe",
        "84ef60a9225c91f656d71588a97c6bc736eace390e4c3d9b5a9f16d6d7d39b3d",
        "OpenJDK21U-jdk_x64_windows_hotspot_21.0.13.1_2.zip",
        "https://github.com/adoptium/temurin21-binaries/releases/download/jdk-21.0.13.1%2B2/"
        "OpenJDK21U-jdk_x64_windows_hotspot_21.0.13.1_2.zip",
        "bbebea1469996b276683c9299c227b294f85c847039c82633218186a4ad4fbf2",
    ),
    "powershell": ("PowerShell Archive", "Windows PowerShell 5.1.26100.9711, Archive 1.0.1.0", None,
                   "60c9b29843624dd8af6b6a7b26147753be6aeef65098b9a503cc50850afe410f", None, None, None),
    "explorer": ("Windows File Explorer", "Windows ZIP folder handler 10.0.26100.8117", None,
                 "60c9b29843624dd8af6b6a7b26147753be6aeef65098b9a503cc50850afe410f", None, None, None),
    "sevenzip": ("7-Zip", "26.06 x64 (7za)", None,
                 "dd3757f31c97e33776f2590317d4fb12f2da075db3dbb1e3f94d0f2a01d84ffa", None, None, None),
    "lab": ("ZipWiz lab", "0.1.0 frozen matrix binary", None,
            "9544b34737bdcff2cfcbff9f8b6bbd024d759d4195e03d0fb8ef5543b2ef8701", None, None, None),
}
SIGNATURES = {
    "nanazip": {"status": "NotSigned"},
    "pea": {"status": "NotSigned"},
    "bandizip": {"status": "Valid", "signer": "Bandisoft International Inc.",
                 "thumbprint": "5913750EA6A5235CAB33D32662DBB0106E7F688F", "same_signer_on_package": True},
    "jar": {"status": "Valid", "signer": "Eclipse Foundation", "thumbprint": "F621CFCD35923BF836B2C2AED71EE689262AFE5D"},
    "powershell": {"status": "Valid", "signer": "Microsoft Windows", "thumbprint": "667BBA1E1F478221AA65DE4F75187A751B03A453"},
}


def seven_recipe(tool, fmt, codec):
    return (tool, fmt, ("a", f"-t{fmt}", *codec, "-mx=5", *SEVEN_ARGS, "{archive}", "."),
            ("x", *SEVEN_ARGS, "-o{restored}", "{archive}"), "source")


PROFILES = {
    "nanazip-zip-deflate5": seven_recipe("nanazip", "zip", ("-mm=Deflate",)),
    "nanazip-7z-lzma2-5-solid": seven_recipe("nanazip", "7z", ("-m0=LZMA2", "-ms=on")),
    "bandizip8-zip-deflate5": (
        "bandizip", "zip", ("c", "-y", "-l:5", "-t:1", "{archive}", "{members}"),
        ("x", "-y", "-o:{restored}", "{archive}"), "source"),
    "peazip-pea-pcompress2": (
        "pea", "pea", ("PEA", "{archive_stem}", "0", "PCOMPRESS2", "NOALGO", "CRC32", "NOALGO", "HIDDEN",
                       "FROMCL", "{members}"),
        ("UNPEA", "{archive}", "{restored}", "RESETDATE", "RESETATTR", "EXTRACT2DIR", "HIDDEN"), "source"),
    "powershell-archive-optimal": ("powershell", "zip", (*PS_ARGS, PS_CREATE), (*PS_ARGS, PS_RESTORE), "source"),
    "explorer-shell-zip": ("explorer", "zip", (*COM_ARGS, COM_PACK), (*COM_ARGS, COM_RESTORE), "source"),
    "temurin-jar-deflate": (
        "jar", "jar", ("-J-XX:ActiveProcessorCount=1", "--create", "--no-manifest", "--file", "{archive}", "."),
        ("-J-XX:ActiveProcessorCount=1", "--extract", "--file", "{archive}"), "restored"),
    "7z-zip-deflate-5": seven_recipe("sevenzip", "zip", ("-mm=Deflate",)),
    "lab/path-solid-zstd3": (
        "lab", "zwl", ("create", "path-solid-zstd3", "{source}", "{archive}"),
        ("extract", "{archive}", "{restored}"), "source"),
}
MAGIC = {"zip": b"PK\x03\x04", "jar": b"PK\x03\x04", "7z": b"7z\xbc\xaf\x27\x1c",
         "zwl": b"ZWLAB\0\x01\0"}
FIELDS = ("phase", "round", "position", "case", "method", "files", "input_bytes", "archive_bytes",
          "pack_ns", "restore_ns", "archive_sha256", "verified", "status", "error", "program", "format")


def load_cases(inputs):
    found = {}
    manifests = {}
    for root, manifest in inputs:
        manifests[manifest.name] = file_hash(manifest)
        for case in json.loads(manifest.read_text(encoding="utf-8-sig"))["cases"]:
            name = case["name"]
            if name not in CASES:
                continue
            source = (root / name).resolve(strict=True)
            expected = {item["path"]: (item["bytes"], item["sha256"]) for item in case["files"]}
            if name in found or tree(source) != expected or len(expected) != case["file_count"]:
                raise ValueError(f"missing, repeated or changed fixture {name}")
            if sum(size for size, _ in expected.values()) != case["raw_bytes"]:
                raise ValueError(f"incorrect input byte count for {name}")
            found[name] = (source, expected, case)
    if set(found) != set(CASES):
        raise ValueError(f"expected cases {CASES}")
    return found, manifests


def verify_tools(args, selected):
    executables = {}
    details = {}
    for tool in sorted({profile[0] for profile in selected.values()}):
        name, version, relative, exe_hash, package, url, package_hash = TOOLS[tool]
        bound = "powershell" if tool == "explorer" else tool
        exe = (args.tools / relative if relative else getattr(args, bound)).resolve(strict=True)
        if file_hash(exe) != exe_hash or (package and file_hash(args.tools / package) != package_hash):
            raise ValueError(f"{name} binary or package differs from the original run pin")
        details[tool] = {"program": name, "version": version, "executable": exe.name,
                         "executable_sha256": exe_hash, "authenticode_observed": SIGNATURES.get(tool),
                         "package": package, "package_url": url, "package_sha256": package_hash}
        if tool in ("nanazip", "bandizip"):
            details[tool]["bundled_engine_dlls_sha256"] = {
                path.name: file_hash(path) for path in sorted(exe.parent.glob("*.dll"))}
        if tool == "powershell":
            module = exe.parent / "Modules/Microsoft.PowerShell.Archive/Microsoft.PowerShell.Archive.psm1"
            details[tool]["module_sha256"] = file_hash(module)
        if tool == "explorer":
            dll = Path(os.environ["SystemRoot"]) / "System32/zipfldr.dll"
            details[tool]["archive_handler_sha256"] = file_hash(dll)
        executables[tool] = exe
    return executables, details


def timed(stage, argv, cwd, environment):
    executable = Path(argv[0]).name
    start = perf_counter_ns()
    try:
        result = subprocess.run(argv, cwd=cwd, env=environment, stdin=subprocess.DEVNULL,
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=TIMEOUT)
    except subprocess.TimeoutExpired:
        raise RuntimeError(f"{stage}: {executable} timed out after {TIMEOUT} seconds") from None
    except OSError as error:
        raise RuntimeError(f"{stage}: could not start {executable} (OS error {error.errno})") from None
    duration = perf_counter_ns() - start
    if result.returncode:
        raise RuntimeError(f"{stage}: {executable} exited with code {result.returncode}")
    return duration


def command(template, executable, source, paths):
    argv = [executable]
    for token in template:
        if token == "{members}":
            argv.extend(sorted(source.iterdir()))
        elif token in (PS_CREATE, PS_RESTORE, COM_PACK, COM_RESTORE):
            argv.append(token)
        else:
            argv.append(token.format_map(paths))
    return argv


def measure(profile, executable, source, expected, scratch):
    tool, fmt, pack, restore, restore_cwd = profile
    # CopyHere can outlive its caller and can display a dialog even with silent
    # flags. Keep the copied input and both destinations in private scratch.
    if tool == "explorer":
        scratch_area = nullcontext(tempfile.mkdtemp(prefix="desktop-explorer-retained-", dir=scratch))
    else:
        scratch_area = tempfile.TemporaryDirectory(prefix="desktop-cell-", dir=scratch)
    with scratch_area as area:
        work = Path(area)
        archive, restored = work / f"archive.{fmt}", work / "restored"
        if tool not in ("lab", "pea"):
            restored.mkdir()
        if tool == "explorer":
            source = shutil.copytree(source, work / "source")
            archive.write_bytes(b"PK\x05\x06" + bytes(18))
        replacements = {"source": str(source), "archive": str(archive),
                        "archive_stem": str(archive.with_suffix("")), "restored": str(restored)}
        env = None
        if tool in ("powershell", "explorer"):
            env = {**os.environ, "ZIPWIZ_DESKTOP_ARCHIVE": str(archive), "ZIPWIZ_DESKTOP_RESTORE": str(restored)}
            # Use the Windows PowerShell module search defaults in this child only.
            env.pop("PSModulePath", None)
            env.pop("PSMODULEPATH", None)
        if tool == "explorer":
            env.update(ZIPWIZ_DESKTOP_FILE_COUNT=str(len(expected)),
                       ZIPWIZ_DESKTOP_BYTES=str(sum(size for size, _ in expected.values())))
        pack_ns = timed("pack", command(pack, executable, source, replacements), source, env)
        if not archive.is_file():
            raise ValueError(f"pack: missing expected {fmt} archive")
        if fmt in MAGIC:
            with archive.open("rb") as stream:
                if stream.read(len(MAGIC[fmt])) != MAGIC[fmt]:
                    raise ValueError(f"wrong magic for {fmt}")
        size = archive.stat().st_size
        restore_ns = timed("restore", command(restore, executable, source, replacements),
                           restored if restore_cwd == "restored" else source, env)
        actual = tree(restored)
        if actual != expected:
            missing = sorted(expected.keys() - actual.keys())[:3]
            extra = sorted(actual.keys() - expected.keys())[:3]
            changed = sorted(name for name in actual.keys() & expected.keys() if actual[name] != expected[name])[:3]
            raise ValueError(f"tree differs (missing={missing!r}, extra={extra!r}, changed={changed!r})")
        return {"archive_bytes": size, "pack_ns": pack_ns, "restore_ns": restore_ns,
                "archive_sha256": file_hash(archive), "verified": 1, "status": "measured"}


def summarize(rows, destination):
    columns = ("case", "method", "program", "format", "n", "files", "input_bytes", "archive_bytes", "archive_pct",
               "pack_ms", "restore_ms", "pack_min_ms", "pack_max_ms", "restore_min_ms", "restore_max_ms",
               "distinct_archive_digests", "verified")
    with destination.open("x", newline="", encoding="utf-8") as sink:
        writer = csv.DictWriter(sink, fieldnames=columns)
        writer.writeheader()
        for case, method in sorted({(row["case"], row["method"]) for row in rows}):
            trials = [r for r in rows if r["case"] == case and r["method"] == method]
            measured = [r for r in trials if r["phase"] == "measure"]
            if len(measured) != 2 or any(row["verified"] != 1 for row in trials):
                continue
            first = measured[0]
            pack = [row["pack_ns"] / 1e6 for row in measured]
            restore = [row["restore_ns"] / 1e6 for row in measured]
            writer.writerow({**{key: first[key] for key in columns if key in first}, "n": 2,
                             "archive_pct": f"{100 * first['archive_bytes'] / first['input_bytes']:.6f}",
                             "pack_ms": f"{median(pack):.6f}", "restore_ms": f"{median(restore):.6f}",
                             "pack_min_ms": f"{min(pack):.6f}", "pack_max_ms": f"{max(pack):.6f}",
                             "restore_min_ms": f"{min(restore):.6f}", "restore_max_ms": f"{max(restore):.6f}",
                             "distinct_archive_digests": len({row["archive_sha256"] for row in trials})})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", nargs=2, action="append", type=Path, required=True, metavar=("ROOT", "MANIFEST"))
    for name in ("tools", "sevenzip", "lab", "results"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    parser.add_argument("--powershell", type=Path, default=Path(os.environ["SystemRoot"]) /
                        "System32/WindowsPowerShell/v1.0/powershell.exe")
    parser.add_argument("--core", type=int, default=10)
    parser.add_argument("--interactive-explorer", action="store_true",
                        help="Opt in to the attended Shell ZIP workflow, which can display native dialogs")
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument("--method", action="append", choices=PROFILES)
    selection.add_argument("--cell", nargs=2, action="append", metavar=("CASE", "METHOD"),
                           help="Run only the specified case and method pair, repeatable")
    args = parser.parse_args()
    if args.cell:
        planned = [tuple(cell) for cell in args.cell]
        if any(case not in CASES or method not in PROFILES for case, method in planned):
            parser.error("--cell requires a recognized case and method")
        if len(set(planned)) != len(planned):
            parser.error("--cell pairs must be unique")
    else:
        default = [method for method, profile in PROFILES.items()
                   if profile[0] != "explorer" or args.interactive_explorer]
        planned = [(case, method) for case in CASES for method in args.method or default]
    selected = {method: PROFILES[method] for _, method in planned}
    if any(profile[0] == "explorer" for profile in selected.values()) and not args.interactive_explorer:
        parser.error("The Shell ZIP profile requires explicit --interactive-explorer opt-in")
    runner_hash = file_hash(Path(__file__))
    raw, summary, host = (args.results / f"desktop-profiles{suffix}" for suffix in (".csv", "-summary.csv", "-host.json"))
    if any(path.exists() for path in (raw, summary, host)):
        parser.error("desktop profile result files already exist")
    cases, manifests = load_cases(args.input)
    executables, tools = verify_tools(args, selected)
    rng = random.Random(SEED)
    process = psutil.Process()
    initial_affinity = process.cpu_affinity()
    rows = []
    start = datetime.now(timezone.utc).isoformat()
    try:
        process.cpu_affinity([args.core])
        with raw.open("x", newline="", encoding="utf-8") as sink:
            writer = csv.DictWriter(sink, fieldnames=FIELDS)
            writer.writeheader()
            for trial in range(3):
                order = planned.copy()
                rng.shuffle(order)
                for position, (case, method) in enumerate(order):
                    source, expected, manifest = cases[case]
                    tool, extension, *_ = selected[method]
                    row = {"phase": "warmup" if trial == 0 else "measure", "round": trial, "position": position,
                           "case": case, "method": method, "files": manifest["file_count"],
                           "input_bytes": manifest["raw_bytes"], "program": tools[tool]["program"], "format": extension}
                    try:
                        row.update(measure(selected[method], executables[tool], source, expected, args.tools))
                    except OSError as error:
                        row.update(verified=0, status="failed", error=f"archive or output I/O error {error.errno}")
                    except (RuntimeError, ValueError) as error:
                        row.update(verified=0, status="failed", error=str(error))
                    writer.writerow(row)
                    sink.flush()
                    rows.append(row)
                    print(f"{trial} {case} {method} {row['status']} {row.get('error', '')}", flush=True)
    finally:
        process.cpu_affinity(initial_affinity)
    summarize(rows, summary)
    metadata = {
        "started_utc": start, "finished_utc": datetime.now(timezone.utc).isoformat(),
        "os": platform.platform(), "cpu": platform.processor(), "python": platform.python_version(),
        "psutil": psutil.__version__, "affinity_logical_cpu": args.core, "scratch_volume": args.tools.drive,
        "seed": SEED, "timed_rounds": 2, "unscored_warmups": 1, "expected_rows": len(planned) * 3,
        "verified_rows": sum(row["verified"] for row in rows), "timeout_seconds": TIMEOUT,
        "runner_sha256": runner_hash, "fixture_manifests": manifests, "planned_cells": planned,
        "cases": {name: {key: case[key] for key in ("file_count", "raw_bytes", "path_order_tree_sha256")}
                  for name, (_, _, case) in cases.items()},
        "tools": tools, "profiles": {name: {"tool": tool, "extension": fmt, "create": pack,
                                             "extract": restore, "extract_cwd": cwd}
                                    for name, (tool, fmt, pack, restore, cwd) in selected.items()},
        "method": "fresh scratch per cell, native subprocess wall time, cached inputs, randomized each round, exact regular-file tree verification",
        "interactive_explorer": args.interactive_explorer,
        "explorer_scratch_policy": "Retain isolated source and destinations after CopyHere for attended cleanup.",
        "concurrent_work": "Other matrix lanes could share the disk, memory subsystem and OS cache.",
        "unmeasured": {"WinZip": "The command-line add-on requires WinZip 17 or newer. No official portable "
                       "distribution of the product plus add-on was established. No installation or registration performed."},
    }
    with host.open("x", encoding="utf-8") as sink:
        json.dump(metadata, sink, indent=2)
        sink.write("\n")


if __name__ == "__main__":
    main()

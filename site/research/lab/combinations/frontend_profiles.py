#!/usr/bin/env python3
"""Time documented frontend commands inside a private Linux desktop session."""

import argparse
import csv
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import platform
import random
import shutil
import signal
import stat
import subprocess
import tempfile
from time import perf_counter_ns
from zipfile import ZipFile, is_zipfile


HERE = Path(__file__).resolve().parent
CASES = ("ripgrep", "dwd-hamburg", "silesia-dickens")
FIELDS = (
    "phase", "round", "position", "case", "method", "program", "category",
    "files", "input_bytes", "archive_bytes", "pack_ns", "restore_ns",
    "archive_sha256", "verified", "status", "error", "pack_args", "restore_args",
    "source_program", "source_format", "zip_methods",
)
LAB_SOURCE = "0c55cec977cf1b00195dbff352820a07352926f3"
LAB_SHA256 = "94ae12b2ce134b2fe71532799f872b19d975c8846a381f754ffb9ce5c6820da9"


@dataclass(frozen=True)
class Method:
    id: str
    program: str
    format: str
    tools: tuple[str, ...]
    pack: tuple[str, ...]
    extract: tuple[str, ...]
    source_program: str = ""

    @property
    def category(self):
        return "extract-only" if self.source_program else "archive"


METHODS = (
    Method("ark-zip", "Ark", "ZIP", ("ark",),
           ("ark", "--add-to", "{archive}", "{entries}"),
           ("ark", "--batch", "--destination", "{dest}", "{archive}")),
    Method("file-roller-zip", "File Roller", "ZIP", ("file-roller",),
           ("file-roller", "--add-to={archive}", "{entries}"),
           ("file-roller", "--extract-to={dest}", "{archive}")),
    Method("engrampa-zip", "Engrampa", "ZIP", ("engrampa",),
           ("engrampa", "--add-to={archive}", "{entries}"),
           ("engrampa", "--extract-to={dest}", "{archive}")),
    Method("xarchiver-zip-extract", "Xarchiver", "ZIP", ("xarchiver",), (),
           ("xarchiver", "--extract-to={dest}", "{archive}"), "Info-ZIP"),
    Method("unar-zip-extract", "The Unarchiver", "ZIP", ("unar",), (),
           ("unar", "-q", "-D", "-o", "{dest}", "{archive}"), "Info-ZIP"),
    Method("unar-7z-extract", "The Unarchiver", "7z", ("unar",), (),
           ("unar", "-q", "-D", "-o", "{dest}", "{archive}"), "7-Zip"),
    Method("infozip-deflate6", "Info-ZIP", "ZIP", ("zip", "unzip"),
           ("zip", "-q", "-6", "-r", "{archive}", "{entries}"),
           ("unzip", "-qq", "{archive}", "-d", "{dest}")),
    Method("lab-solid-zstd8", "ZipWiz Lab", "ZWL", ("zipwiz-lab",),
           ("zipwiz-lab", "create", "path-solid-zstd8", "{source}", "{archive}"),
           ("zipwiz-lab", "extract", "{archive}", "{dest}")),
)
PACKAGES = {
    "ark": "ark", "file-roller": "file-roller", "engrampa": "engrampa",
    "xarchiver": "xarchiver", "unar": "unar", "zip": "zip", "unzip": "unzip",
    "7zz": "7zip", "7z": "p7zip-full",
}


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def manifest(directory):
    contents = {}
    for path in directory.rglob("*"):
        mode = path.lstat().st_mode
        if stat.S_ISDIR(mode):
            continue
        name = path.relative_to(directory).as_posix()
        if not stat.S_ISREG(mode):
            raise ValueError(f"non-regular output {name!r}")
        contents[name] = (path.stat().st_size, sha256(path))
    return contents


def verify(directory, expected):
    observed = manifest(directory)
    if observed != expected:
        missing = sorted(expected.keys() - observed.keys())[:3]
        extra = sorted(observed.keys() - expected.keys())[:3]
        changed = sorted(name for name in observed.keys() & expected.keys()
                         if observed[name] != expected[name])[:3]
        raise ValueError(f"manifest mismatch: missing={missing}, extra={extra}, changed={changed}")


def public_fixtures(args, scratch):
    fixtures = {}
    for receipt_name, root in (("fixtures.json", args.fixture_root),
                               ("transfer-fixtures.json", args.validation_root)):
        receipt_path = HERE / "results" / receipt_name
        receipt = json.loads(receipt_path.read_text(encoding="utf-8"))
        for case in receipt["cases"]:
            name = case["name"]
            if name not in args.cases:
                continue
            expected = {item["path"]: (item["bytes"], item["sha256"]) for item in case["files"]}
            source = scratch / name
            shutil.copytree(root / name, source, symlinks=True)
            verify(source, expected)
            entries = tuple(sorted(item.name for item in source.iterdir()))
            if any(name.startswith("-") for name in entries):
                raise ValueError("top-level fixture arguments may not start with a dash")
            fixtures[name] = (source, entries, expected, {
                "file_count": case["file_count"],
                "raw_bytes": case["raw_bytes"],
                "path_order_tree_sha256": case["path_order_tree_sha256"],
                "input_receipt": receipt_name,
                "input_receipt_sha256": sha256(receipt_path),
            })
    if set(fixtures) != set(args.cases):
        raise ValueError(f"missing fixtures {sorted(set(args.cases) - fixtures.keys())}")
    return fixtures


def command(template, executables, source, entries, artifact, restored):
    if not template:
        return []
    values = {"source": source, "archive": artifact, "dest": restored}
    args = [str(executables[template[0]])]
    for part in template[1:]:
        if part == "{entries}":
            args.extend(entries)
        else:
            args.append(part.format(**values))
    return args


def timed(args, cwd, env, timeout):
    with tempfile.TemporaryFile() as logs:
        start = perf_counter_ns()
        with subprocess.Popen(args, cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                              stdout=logs, stderr=subprocess.STDOUT, start_new_session=True) as proc:
            try:
                code = proc.wait(timeout)
            except subprocess.TimeoutExpired:
                os.killpg(proc.pid, signal.SIGKILL)
                proc.wait()
                logs.seek(0)
                details = logs.read(1200).decode(errors="replace").strip()
                raise TimeoutError(f"{Path(args[0]).name} exceeded {timeout}s: {details}") from None
        duration = perf_counter_ns() - start
        if code:
            logs.seek(0)
            details = logs.read(2000).decode(errors="replace").strip()
            raise ValueError(f"{Path(args[0]).name} exit {code}: {details}")
        return duration


def app_environment(work):
    env = {
        "PATH": "/usr/bin:/bin", "LC_ALL": "C.UTF-8", "TZ": "UTC",
        "DISPLAY": os.environ["DISPLAY"],
        "DBUS_SESSION_BUS_ADDRESS": os.environ["DBUS_SESSION_BUS_ADDRESS"],
        "XAUTHORITY": os.environ["XAUTHORITY"],
        "GDK_BACKEND": "x11", "QT_QPA_PLATFORM": "xcb",
        "GSETTINGS_BACKEND": "memory", "NO_AT_BRIDGE": "1",
        "OMP_NUM_THREADS": "1", "ZSTD_NBTHREADS": "1",
    }
    for key in ("HOME", "TMPDIR", "XDG_RUNTIME_DIR", "XDG_CONFIG_HOME",
                "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME"):
        directory = work / key.lower()
        directory.mkdir(mode=0o700)
        env[key] = str(directory)
    return env


def preparation(args, seven, fixtures, env, work, methods):
    artifacts = {}
    for name, (source, entries, expected, _) in fixtures.items():
        for format_name in sorted({m.format for m in methods if m.source_program}):
            artifact = work / f"{name}.{format_name.lower()}"
            if format_name == "ZIP":
                pack = ["/usr/bin/zip", "-q", "-6", "-r", str(artifact), *entries]
                unpack = ["/usr/bin/unzip", "-qq", str(artifact)]
            else:
                pack = [str(seven), "a", "-t7z", "-m0=LZMA2", "-mx=5", "-mmt=1",
                        "-ms=on", "-bd", str(artifact), *entries]
                unpack = [str(seven), "x", "-mmt=1", "-y", str(artifact)]
            timed(pack, source, env, args.timeout)
            with tempfile.TemporaryDirectory(dir=work, prefix="reference-") as restored:
                timed(unpack, restored, env, args.timeout)
                verify(Path(restored), expected)
            artifacts[name, format_name] = (artifact, {
                "bytes": artifact.stat().st_size, "sha256": sha256(artifact),
                "source_pack_args": pack, "source_verification_args": unpack,
            })
    return artifacts


def tool_receipt(tool, path):
    if tool == "zipwiz-lab":
        version = LAB_SOURCE
    else:
        version = subprocess.check_output(
            ["dpkg-query", "-W", "-f", "${Version}", PACKAGES[tool]], text=True).strip()
    return {"executable": str(path), "binary_sha256": sha256(path), "version": version}


def record_trial(method, fixture, prebuilt, args, executables, env, work, row):
    source, entries, expected, _ = fixture
    with tempfile.TemporaryDirectory(dir=work, prefix="trial-") as folder:
        trial = Path(folder)
        artifact = prebuilt or trial / f"payload.{method.format.lower()}"
        restored = trial / "restored"
        if method.format != "ZWL":
            restored.mkdir()
        pack = command(method.pack, executables, source, entries, artifact, restored)
        extract = command(method.extract, executables, source, entries, artifact, restored)
        row.update(pack_args=json.dumps(pack), restore_args=json.dumps(extract))
        if pack:
            row["pack_ns"] = timed(pack, source, env, args.timeout)
        row["archive_bytes"] = artifact.stat().st_size
        if not row["archive_bytes"]:
            raise ValueError("archive is empty")
        row["archive_sha256"] = sha256(artifact)
        if method.format == "ZIP":
            if not is_zipfile(artifact):
                raise ValueError("the application did not produce a ZIP file")
            with ZipFile(artifact) as zip_file:
                row["zip_methods"] = ",".join(map(str, sorted({
                    item.compress_type for item in zip_file.infolist() if not item.is_dir()
                })))
        row["restore_ns"] = timed(extract, trial, env, args.timeout)
        verify(restored, expected)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixture-root", required=True, type=Path)
    parser.add_argument("--validation-root", required=True, type=Path)
    parser.add_argument("--lab", required=True, type=Path)
    parser.add_argument("--output-dir", required=True, type=Path)
    parser.add_argument("--image-id", required=True)
    parser.add_argument("--base-image-id", required=True)
    parser.add_argument("--cpu", type=int, default=2)
    parser.add_argument("--seed", type=int, default=128_704)
    parser.add_argument("--timeout", type=int, choices=range(1, 61), default=60)
    parser.add_argument("--warmups", type=int, default=1)
    parser.add_argument("--rounds", type=int, default=2)
    parser.add_argument("--cases", nargs="+", choices=CASES, default=CASES)
    parser.add_argument("--methods", nargs="+", choices=[m.id for m in METHODS])
    args = parser.parse_args()
    if os.sched_getaffinity(0) != {args.cpu}:
        parser.error(f"this lane requires affinity to logical CPU {args.cpu} only")
    if sha256(args.lab) != LAB_SHA256:
        parser.error("ZipWiz Lab executable hash does not match the frozen comparator")
    methods = tuple(m for m in METHODS if args.methods is None or m.id in args.methods)
    tool_names = {tool for m in methods for tool in m.tools} | {"zip", "unzip"}
    executables = {"zipwiz-lab": args.lab}
    for name in sorted(tool_names - executables.keys()):
        executables[name] = Path(shutil.which(name) or f"/usr/bin/{name}")
    seven_name = "7zz" if shutil.which("7zz") else "7z"
    seven = Path(shutil.which(seven_name) or f"/usr/bin/{seven_name}")
    args.output_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="zipwiz-frontend-") as temp:
        work = Path(temp)
        env = app_environment(work)
        fixtures = public_fixtures(args, work)
        sources = preparation(args, seven, fixtures, env, work, methods)
        software = {name: tool_receipt(name, path) for name, path in executables.items()
                    if name in tool_names}
        receipt = {
            "platform": platform.platform(),
            "distribution": platform.freedesktop_os_release()["PRETTY_NAME"],
            "processor": next(line.partition(":")[2].strip() for line in
                              Path("/proc/cpuinfo").read_text().splitlines() if line.startswith("model name")),
            "cpu_affinity": sorted(os.sched_getaffinity(0)),
            "filesystem": subprocess.check_output(["stat", "-f", "-c", "%T", work], text=True).strip(),
            "environment": "Docker Desktop under WSL2, private Xvfb and session D-Bus",
            "image_id": args.image_id,
            "base_image_id": args.base_image_id,
            "package_versions": dict(line.split("\t") for line in subprocess.check_output(
                ["dpkg-query", "-W", "-f", "${binary:Package}\t${Version}\n"], text=True).splitlines()),
            "python": platform.python_version(),
            "runner_sha256": sha256(Path(__file__)),
            "warmups": args.warmups,
            "measured_rounds": args.rounds,
            "seed": args.seed,
            "timeout_seconds_per_command": args.timeout,
            "timing": "Wall time with application startup and completed writes; no fsync or cache flush. Verification and source ZIP/7z builds are outside timing.",
            "cases": {name: case[3] for name, case in fixtures.items()},
            "expected_case_methods": {name: [m.id for m in methods] for name in fixtures},
            "methods": [{"id": m.id, "program": m.program, "category": m.category,
                         "format": m.format, "tools": [software[tool] for tool in m.tools]}
                        for m in methods],
            "read_only_sources": {f"{name}/{fmt}": data[1] for (name, fmt), data in sources.items()},
            "read_only_source_writer_tools": [tool_receipt(name, executables[name])
                                              for name in ("zip", "unzip")] + [tool_receipt(seven_name, seven)],
            "omissions": {
                "Xarchiver create": "Documented --compress asks for an archive name in a dialog.",
                "The Unarchiver create/macOS GUI": "The supported cross-platform command is unar and only extracts.",
            },
        }
        cases_and_methods = [(name, method) for name in fixtures for method in methods]
        rng = random.Random(args.seed)
        with (args.output_dir / "frontend-profiles.csv").open("w", encoding="utf-8", newline="") as stream:
            writer = csv.DictWriter(stream, FIELDS)
            writer.writeheader()
            for phase, count in (("warmup", args.warmups), ("measured", args.rounds)):
                for round_number in range(1, count + 1):
                    rng.shuffle(cases_and_methods)
                    for position, (name, method) in enumerate(cases_and_methods, 1):
                        fixture = fixtures[name]
                        owner = sources.get((name, method.format)) if method.source_program else None
                        row = {
                            "phase": phase, "round": round_number, "position": position,
                            "case": name, "method": method.id, "program": method.program,
                            "category": method.category, "files": len(fixture[2]),
                            "input_bytes": fixture[3]["raw_bytes"], "source_program": method.source_program,
                            "source_format": method.format if method.source_program else "",
                        }
                        try:
                            record_trial(method, fixture, owner[0] if owner else None, args,
                                         executables, env, work, row)
                        except (OSError, ValueError, TimeoutError) as error:
                            row.update(verified=0, status="timeout" if isinstance(error, TimeoutError) else "failed",
                                       error=str(error))
                        else:
                            row.update(verified=1, status="ok")
                        writer.writerow(row)
                        stream.flush()
                        print(f"{phase} {round_number} {name} {method.id} {row['status']} {row.get('error', '')}",
                              flush=True)
        (args.output_dir / "frontend-profiles-host.json").write_text(
            json.dumps(receipt, indent=2, sort_keys=True) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()

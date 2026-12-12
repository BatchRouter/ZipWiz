#!/usr/bin/env python3
"""Measure Linux file-tree archive workflows with pinned inputs and restore checks."""

import argparse
import csv
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import platform
import random
import resource
import shutil
import signal
import stat
import subprocess
import tempfile
from time import perf_counter_ns


RESULTS = Path(__file__).resolve().parent / "results"
CASES = ("ripgrep", "dwd-hamburg", "silesia-dickens")
FIELDS = ("phase", "round", "position", "case", "method", "program", "category",
          "files", "input_bytes", "archive_bytes", "pack_ns", "restore_ns",
          "archive_sha256", "verified", "status", "error")
LAB_REVISION = "0c55cec977cf1b00195dbff352820a07352926f3"


@dataclass(frozen=True)
class Method:
    id: str
    program: str
    format: str
    tools: tuple[str, ...]
    category: str = "archive"


METHODS = (
    Method("gnu-tar-gzip6", "GNU tar", "tar+gzip", ("tar", "gzip")),
    Method("gnu-tar-xz6", "GNU tar", "tar+xz", ("tar", "xz")),
    Method("gnu-tar-zstd3", "GNU tar", "tar+zstd", ("tar", "zstd")),
    Method("bsdtar-gzip6", "bsdtar", "tar+gzip", ("bsdtar",)),
    Method("infozip-deflate6", "Info-ZIP", "ZIP Deflate", ("zip", "unzip")),
    Method("7zz-lzma2-5", "7-Zip", "solid 7z LZMA2", ("7zz",)),
    Method("gnu-cpio-newc", "GNU cpio", "cpio newc", ("cpio",)),
    Method("pax-ustar", "pax", "ustar", ("pax",)),
    Method("lrzip-default", "Lrzip", "tar+lrzip LZMA", ("lrzip", "tar")),
    Method("gnu-shar-binary", "GNU sharutils", "shar uuencoded", ("shar", "uudecode", "bwrap", "sh")),
    Method("arj-default", "ARJ", "ARJ", ("arj",)),
    Method("bsdcpio-newc", "bsdcpio", "cpio newc", ("bsdcpio",)),
    Method("dar-gzip6", "DAR", "DAR gzip", ("dar",)),
    Method("squashfs-gzip", "SquashFS tools", "SquashFS gzip", ("mksquashfs", "unsquashfs"), "image"),
    Method("dwarfs-level7", "DwarFS", "DwarFS level 7", ("mkdwarfs", "dwarfsextract"), "image"),
    Method("genisoimage-rock-ridge", "genisoimage", "ISO9660 Rock Ridge", ("genisoimage", "bsdtar"), "image"),
    Method("borg-zstd3", "BorgBackup", "Borg repository zstd", ("borg",), "repository"),
    Method("restic-auto", "restic", "restic repository auto", ("restic",), "repository"),
    Method("gnu-ar-store", "GNU ar", "GNU ar (stored)", ("ar",)),
    Method("lab-solid-zstd8", "ZipWiz Lab", "ZWL solid zstd8", ("zipwiz-lab",)),
    Method("lab-auto-sampled", "ZipWiz Lab", "ZWL auto-sampled-v1", ("zipwiz-lab",)),
)


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def manifest(root):
    entries = {}
    for path in sorted(root.rglob("*"), key=lambda item: item.as_posix()):
        mode = path.lstat().st_mode
        if stat.S_ISDIR(mode):
            continue
        if not stat.S_ISREG(mode):
            raise ValueError(f"non-regular member {path.relative_to(root)}")
        name = path.relative_to(root).as_posix()
        if path.name.startswith("-") or any(char in name for char in "\r\n\\"):
            raise ValueError(f"unsupported test filename {name!r}")
        entries[name] = (path.stat().st_size, sha256(path))
    return entries


def tree_digest(entries):
    digest = hashlib.sha256()
    for path, (size, checksum) in sorted(entries.items()):
        digest.update(f"{path}\0{size}\0{checksum}\n".encode())
    return digest.hexdigest()


def public_fixtures(args, fixtures):
    selected = {}
    for filename, root in (("fixtures.json", args.fixture_root),
                           ("transfer-fixtures.json", args.validation_root)):
        receipt = json.loads((RESULTS / filename).read_text(encoding="utf-8"))
        for case in receipt["cases"]:
            if case["name"] not in args.cases:
                continue
            target = fixtures / case["name"]
            source = root / case["name"]
            expected = {item["path"]: (item["bytes"], item["sha256"]) for item in case["files"]}
            if manifest(source) != expected:
                raise ValueError(f"{source} differs from {filename}")
            shutil.copytree(source, target)
            if manifest(target) != expected:
                raise ValueError(f"copy of {source} differs from {filename}")
            selected[case["name"]] = (target, expected, {
                "file_count": case["file_count"],
                "raw_bytes": case["raw_bytes"],
                "path_order_tree_sha256": case["path_order_tree_sha256"],
                "verification_tree_sha256": tree_digest(expected),
                "origin": case["origin"],
                "input_receipt": filename,
            })
    if set(selected) != set(args.cases):
        raise ValueError(f"fixture receipt missing cases {set(args.cases).difference(selected)}")
    return selected


def make_environment(args, work):
    home = work / "home"
    home.mkdir()
    temp = work / "tmp"
    temp.mkdir()
    prefix_bin = args.prefix / "usr/bin"
    libraries = args.prefix / "usr/lib/x86_64-linux-gnu"
    return {
        "PATH": f"{prefix_bin}:{args.prefix / 'bin'}:/usr/bin:/bin",
        "LD_LIBRARY_PATH": str(libraries),
        "PYTHONPATH": str(args.prefix / "usr/lib/python3/dist-packages"),
        "LC_ALL": "C.UTF-8",
        "TZ": "UTC",
        "HOME": str(home),
        "TMPDIR": str(temp),
        "OMP_NUM_THREADS": "1",
        "GOMAXPROCS": "1",
        "XZ_OPT": "-T1",
        "ZSTD_NBTHREADS": "1",
        "BORG_BASE_DIR": str(home),
        "BORG_UNKNOWN_UNENCRYPTED_REPO_ACCESS_IS_OK": "yes",
        "BORG_RELOCATED_REPO_ACCESS_IS_OK": "yes",
    }


def invoke(command, cwd, env, timeout, *, feed=None, stdin=None, stdout=None):
    with open(stdin, "rb") if stdin else open(os.devnull, "rb") as source, \
            open(stdout, "wb") if stdout else tempfile.TemporaryFile() as output, \
            tempfile.TemporaryFile() as errors:
        with subprocess.Popen(
            list(map(str, command)), cwd=cwd, env=env,
            stdin=subprocess.PIPE if feed is not None else source,
            stdout=output, stderr=errors, start_new_session=True,
        ) as process:
            try:
                process.communicate(input=feed, timeout=timeout)
            except subprocess.TimeoutExpired:
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()
                raise
            if process.returncode:
                errors.seek(0)
                message = errors.read(4096).decode(errors="replace").strip()
                if not message:
                    output.seek(0)
                    message = output.read(2048).decode(errors="replace").strip()
                raise ValueError(f"{Path(command[0]).name} exit {process.returncode}: {message}")


def sandbox_command(prefix, executables, artifact, restored):
    bwrap = executables["bwrap"]
    command = [bwrap, "--unshare-all", "--die-with-parent", "--new-session",
               "--clearenv", "--setenv", "PATH", "/tools:/usr/bin:/bin",
               "--setenv", "LC_ALL", "C.UTF-8", "--setenv", "HOME", "/restore",
               "--ro-bind", "/usr", "/usr", "--symlink", "usr/bin", "/bin",
               "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib64", "/lib64",
               "--dev", "/dev", "--tmpfs", "/tmp",
               "--ro-bind", prefix / "usr/bin", "/tools", "--ro-bind", artifact, "/archive.sh",
               "--bind", restored, "/restore", "--chdir", "/restore",
               "/bin/sh", "/archive.sh"]
    return command


def workflow(method, args, executables, source, paths, work, env):
    artifact_dir = work / "artifacts"
    artifact_dir.mkdir()
    artifact = artifact_dir / "archive"
    restored = work / "restored"
    if not method.id.startswith(("lab-", "squashfs-")):
        restored.mkdir()
    temp_tar = work / "tar-intermediate"
    member_list = ("\n".join(paths) + "\n").encode()

    def run(tool, *values, cwd=source, **streams):
        invoke([executables[tool], *values], cwd, env, args.timeout, **streams)

    start = perf_counter_ns()
    name = method.id
    if name.startswith("gnu-tar-"):
        flags = {"gnu-tar-gzip6": "z", "gnu-tar-xz6": "J", "gnu-tar-zstd3": ""}[name]
        extra = ["--zstd"] if name == "gnu-tar-zstd3" else []
        run("tar", f"-c{flags}f", artifact, *extra, ".")
    elif name.startswith("bsdtar-"):
        run("bsdtar", "-czf", artifact, "--options", "gzip:compression-level=6", ".")
    elif name.startswith("infozip-"):
        artifact = artifact.with_suffix(".zip")
        run("zip", "-q", "-6", "-r", artifact, ".")
    elif name.startswith("7zz-"):
        artifact = artifact.with_suffix(".7z")
        run("7zz", "a", "-t7z", "-m0=LZMA2", "-mx=5", "-mmt=1", "-ms=on", artifact, ".")
    elif name == "gnu-cpio-newc":
        run("cpio", "--quiet", "-o", "-H", "newc", feed=member_list, stdout=artifact)
    elif name == "bsdcpio-newc":
        run("bsdcpio", "--quiet", "-o", "--format", "newc", feed=member_list, stdout=artifact)
    elif name.startswith("pax-"):
        run("pax", "-w", "-x", "ustar", "-f", artifact, ".")
    elif name.startswith("lrzip-"):
        run("tar", "-cf", temp_tar, ".")
        run("lrzip", "-q", "-p", "1", "-o", artifact, temp_tar)
        temp_tar.unlink()
    elif name.startswith("gnu-shar-"):
        run("shar", "--uuencode", "--no-timestamp", "--no-i18n", "--quiet-unshar", *paths, stdout=artifact)
    elif name.startswith("arj-"):
        artifact = artifact.with_suffix(".arj")
        listed = work / "arj-inputs"
        listed.write_bytes(member_list)
        run("arj", "a", "-y", artifact, f"!{listed}")
    elif name.startswith("dar-"):
        run("dar", "-Q", "-w", "-c", artifact, "-R", source, "-zgzip:6")
    elif name.startswith("squashfs-"):
        run("mksquashfs", source, artifact, "-noappend", "-processors", "1", "-comp", "gzip",
            "-all-root", "-no-xattrs", "-mkfs-time", "0", "-all-time", "0")
    elif name.startswith("dwarfs-"):
        run("mkdwarfs", "-i", source, "-o", artifact, "-l", "7", "-N", "1")
    elif name.startswith("genisoimage-"):
        run("genisoimage", "-quiet", "-R", "-iso-level", "3", "-o", artifact, ".")
    elif name.startswith("borg-"):
        run("borg", "init", "--encryption", "none", artifact)
        run("borg", "create", "--compression", "zstd,3", f"{artifact}::tree", ".")
    elif name.startswith("restic-"):
        password = artifact_dir / "restore-password"
        password.write_bytes(b"zipwiz public fixture test\n")
        env.update(RESTIC_PASSWORD_FILE=str(password), RESTIC_REPOSITORY=str(artifact))
        run("restic", "--no-cache", "init")
        run("restic", "--no-cache", "backup", "--compression", "auto", ".")
    elif name.startswith("gnu-ar-"):
        run("ar", "rcP", artifact, *paths)
    elif name.startswith("lab-"):
        config = args.lab_zstd if name == "lab-solid-zstd8" else args.lab_portfolio
        run("zipwiz-lab", "create", config, source, artifact)
    else:
        raise ValueError(f"no workflow for {name}")
    pack_ns = perf_counter_ns() - start

    stored = manifest(artifact_dir)
    sizes = sum(size for size, _ in stored.values())
    if not sizes:
        raise ValueError("pack produced no artifact")
    checksum = next(iter(stored.values()))[1] if len(stored) == 1 else tree_digest(stored)

    start = perf_counter_ns()
    if name.startswith("gnu-tar-"):
        run("tar", "-xf", artifact, cwd=restored)
    elif name.startswith(("bsdtar-", "genisoimage-")):
        run("bsdtar", "-xf", artifact, cwd=restored)
    elif name.startswith("infozip-"):
        run("unzip", "-qq", artifact, cwd=restored)
    elif name.startswith("7zz-"):
        run("7zz", "x", "-mmt=1", "-y", artifact, cwd=restored)
    elif name == "gnu-cpio-newc":
        run("cpio", "--quiet", "-id", "--no-absolute-filenames", cwd=restored, stdin=artifact)
    elif name == "bsdcpio-newc":
        run("bsdcpio", "--quiet", "-id", cwd=restored, stdin=artifact)
    elif name.startswith("pax-"):
        run("pax", "-r", "-f", artifact, cwd=restored)
    elif name.startswith("lrzip-"):
        run("lrzip", "-q", "-d", "-p", "1", "-o", temp_tar, artifact, cwd=restored)
        run("tar", "-xf", temp_tar, cwd=restored)
    elif name.startswith("gnu-shar-"):
        invoke(sandbox_command(args.prefix, executables, artifact, restored), restored, env, args.timeout)
    elif name.startswith("arj-"):
        run("arj", "x", "-y", artifact, cwd=restored)
    elif name.startswith("dar-"):
        run("dar", "-Q", "-w", "-O", "-x", artifact, "-R", restored)
    elif name.startswith("squashfs-"):
        run("unsquashfs", "-no-progress", "-processors", "1", "-d", restored, artifact)
    elif name.startswith("dwarfs-"):
        run("dwarfsextract", "-i", artifact, "-o", restored, "-n", "1")
    elif name.startswith("borg-"):
        env["BORG_BASE_DIR"] = str(work / "restore-cache")
        run("borg", "extract", f"{artifact}::tree", cwd=restored)
    elif name.startswith("restic-"):
        run("restic", "--no-cache", "restore", "latest", "--target", restored, cwd=restored)
    elif name.startswith("gnu-ar-"):
        # GNU ar derives paths from headers when using P. It does not create parent directories.
        listed = work / "members"
        run("ar", "tP", artifact, cwd=restored, stdout=listed)
        for member in listed.read_text(encoding="utf-8").splitlines():
            relative = Path(member)
            if relative.is_absolute() or ".." in relative.parts:
                raise ValueError(f"unsafe archive member {member!r}")
            (restored / relative).parent.mkdir(parents=True, exist_ok=True)
        run("ar", "xP", artifact, cwd=restored)
    elif name.startswith("lab-"):
        run("zipwiz-lab", "extract", artifact, restored)
    restore_ns = perf_counter_ns() - start
    return restored, stored, sizes, checksum, pack_ns, restore_ns


def get_version(tool, file, env, cwd, package_records):
    if tool == "zipwiz-lab":
        return f"Frozen source {LAB_REVISION}"
    if tool == "sh" and file.name == "dash":
        version = subprocess.check_output(
            ["/usr/bin/dpkg-query", "-W", "-f=${Version}", "dash"], text=True, timeout=10,
        ).strip()
        return f"Ubuntu dash {version}"
    flags = {
        "7zz": ["i"], "zip": ["-v"], "unzip": ["-v"], "arj": [],
        "genisoimage": ["-version"], "restic": ["version"],
        "mksquashfs": ["-version"], "unsquashfs": ["-version"],
        "mkdwarfs": ["--help"], "dwarfsextract": ["--help"],
    }
    result = subprocess.run([file, *flags.get(tool, ["--version"])], env=env, cwd=cwd,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=10)
    lines = result.stdout.decode(errors="replace").splitlines()
    if tool == "zip":
        matching = [line.strip() for line in lines if line.startswith("This is Zip ")]
    else:
        matching = [line.strip() for line in lines if line.strip() and
                    ("version" in line.casefold() or tool.casefold() in line.casefold())]
    versions = matching or [line.strip() for line in lines if line.strip()]
    return (versions or [package_records.get(tool, {}).get("version", "see package provenance")])[0]


def options():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixture-root", required=True, type=Path)
    parser.add_argument("--validation-root", required=True, type=Path)
    parser.add_argument("--prefix", required=True, type=Path)
    parser.add_argument("--lab", required=True, type=Path)
    parser.add_argument("--7zz", dest="sevenzip", type=Path)
    parser.add_argument("--dwarfs-bin", type=Path)
    parser.add_argument("--scratch", required=True, type=Path)
    parser.add_argument("--output-dir", required=True, type=Path)
    parser.add_argument("--package-receipt", type=Path)
    parser.add_argument("--rustc-receipt", type=Path)
    parser.add_argument("--cases", nargs="+", choices=CASES, default=CASES)
    parser.add_argument("--methods", nargs="+", choices=[m.id for m in METHODS])
    parser.add_argument("--cpu", type=int, default=6)
    parser.add_argument("--warmups", type=int, default=1)
    parser.add_argument("--rounds", type=int, default=2)
    parser.add_argument("--timeout", type=int, default=120)
    parser.add_argument("--seed", type=int, default=0x5EED)
    parser.add_argument("--lab-zstd", default="path-solid-zstd8")
    parser.add_argument("--lab-portfolio", default="auto-sampled-v1")
    args = parser.parse_args()
    if args.warmups < 0 or args.rounds < 1 or args.timeout < 1:
        parser.error("rounds and timeout must be positive and warmups cannot be negative")
    return args


def main():
    args = options()
    os.sched_setaffinity(0, {args.cpu})
    resource.setrlimit(resource.RLIMIT_FSIZE, (512 << 20, 512 << 20))
    args.output_dir.mkdir(parents=True, exist_ok=True)
    package_records = {}
    if args.package_receipt:
        for record in args.package_receipt.read_text(encoding="utf-8").splitlines():
            package, version, checksum = record.split("\t")
            package_records[package] = {"version": version, "sha256": checksum}
    with tempfile.TemporaryDirectory(prefix="linux-archivers-", dir=args.scratch) as root:
        work = Path(root)
        fixtures = work / "fixtures"
        fixtures.mkdir()
        cases = public_fixtures(args, fixtures)
        env = make_environment(args, work)
        methods = [method for method in METHODS if args.methods is None or method.id in args.methods]
        names = {tool for method in methods for tool in method.tools}
        executables = {tool: Path(path).resolve() for tool in sorted(names)
                       if (path := shutil.which(tool, path=env["PATH"])) is not None}
        if "7zz" in names:
            sevenzip = args.sevenzip or args.prefix / "usr/lib/7zip/7z"
            if sevenzip.is_file():
                executables["7zz"] = sevenzip.resolve()
        if args.dwarfs_bin:
            for tool in ("mkdwarfs", "dwarfsextract"):
                executable = args.dwarfs_bin / tool
                if tool in names and executable.is_file():
                    executables[tool] = executable.resolve()
        if "zipwiz-lab" in names and args.lab.is_file():
            executables["zipwiz-lab"] = args.lab.resolve()
        tools = {}
        for tool, path in executables.items():
            try:
                version = get_version(tool, path, env, work, package_records)
            except subprocess.TimeoutExpired:
                version = "version probe timed out"
            label = str(path)
            if path.is_relative_to(args.prefix):
                label = str(Path("isolated-prefix") / path.relative_to(args.prefix))
            elif tool == "zipwiz-lab":
                label = "frozen-source/target/release/zipwiz-lab"
            elif tool == "7zz" and args.sevenzip:
                label = "isolated-7zip/7zz"
            elif tool in {"mkdwarfs", "dwarfsextract"} and args.dwarfs_bin:
                label = f"isolated-dwarfs/{tool}"
            if tool == "pax" and "pax" in package_records:
                version = "Ubuntu pax " + package_records["pax"]["version"]
            tools[tool] = {"executable": label, "binary_sha256": sha256(path), "version": version}
        receipt = {
            "platform": platform.platform(),
            "distribution": platform.freedesktop_os_release().get("PRETTY_NAME"),
            "processor": next((line.split(":", 1)[1].strip()
                               for line in Path("/proc/cpuinfo").read_text().splitlines()
                               if line.startswith("model name")), None),
            "cpu_affinity": sorted(os.sched_getaffinity(0)),
            "filesystem": subprocess.check_output(["stat", "-f", "-c", "%T", work], text=True).strip(),
            "python": platform.python_version(),
            "warmups": args.warmups,
            "measured_rounds": args.rounds,
            "seed": args.seed,
            "timeout_seconds_per_command": args.timeout,
            "timing": "Python wall clock including native process start and complete workflow, excluding hash checks.",
            "cases": {name: case[2] for name, case in cases.items()},
            "methods": [
                {"id": method.id, "program": method.program, "category": method.category,
                 "format": method.format, "tools": [tools.get(tool, {"executable": tool, "missing": True})
                                                     for tool in method.tools]}
                for method in methods
            ],
            "downloaded_packages": package_records,
            "lab_revision": LAB_REVISION,
            "lab_config_ids": {"lab-solid-zstd8": args.lab_zstd, "lab-auto-sampled": args.lab_portfolio},
            "rustc": args.rustc_receipt.read_text(encoding="utf-8") if args.rustc_receipt else None,
        }
        receipt["expected_case_methods"] = {name: [method.id for method in methods] for name in cases}
        rng = random.Random(args.seed)
        unavailable = {}
        with (args.output_dir / "linux-archivers.csv").open("w", newline="", encoding="utf-8") as file:
            table = csv.DictWriter(file, fieldnames=FIELDS)
            table.writeheader()
            for phase, repeats in (("warmup", args.warmups), ("measured", args.rounds)):
                for round_number in range(1, repeats + 1):
                    case_order = list(cases)
                    rng.shuffle(case_order)
                    for name in case_order:
                        order = methods.copy()
                        rng.shuffle(order)
                        source, expected, info = cases[name]
                        for position, method in enumerate(order, 1):
                            row = {"phase": phase, "round": round_number, "position": position,
                                   "case": name, "method": method.id, "program": method.program,
                                   "category": method.category, "files": info["file_count"],
                                   "input_bytes": info["raw_bytes"], "verified": False}
                            missing = [tool for tool in method.tools if tool not in executables]
                            if missing:
                                row.update(status="unavailable", error=f"missing {', '.join(missing)}")
                            elif (name, method.id) in unavailable:
                                row.update(status="unavailable", error=unavailable[name, method.id])
                            else:
                                with tempfile.TemporaryDirectory(prefix="sample-", dir=work) as attempt:
                                    scratch = Path(attempt)
                                    sample_env = make_environment(args, scratch)
                                    try:
                                        output = workflow(method, args, executables, source,
                                                          sorted(expected), scratch, sample_env)
                                        restored, _, sizes, digest, pack_ns, restore_ns = output
                                        actual = manifest(restored)
                                        if actual != expected:
                                            missing = sorted(expected.keys() - actual.keys())
                                            extra = sorted(actual.keys() - expected.keys())
                                            changed = sorted(key for key in expected.keys() & actual.keys()
                                                             if expected[key] != actual[key])
                                            raise ValueError(f"restore mismatch missing={missing[:3]} "
                                                             f"extra={extra[:3]} changed={changed[:3]}")
                                        row.update(status="ok", archive_bytes=sizes, archive_sha256=digest,
                                                   pack_ns=pack_ns, restore_ns=restore_ns, verified=True)
                                    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
                                        if isinstance(error, subprocess.TimeoutExpired):
                                            message = f"{Path(error.cmd[0]).name} exceeded {args.timeout}s"
                                        else:
                                            message = str(error).replace(str(scratch), "<sample>").replace("\n", " ")[:750]
                                        row.update(status="failed", error=message)
                                        if phase == "warmup":
                                            unavailable[name, method.id] = message
                            table.writerow(row)
                            file.flush()
                            if phase == "warmup" or row["status"] != "ok":
                                print(f"{phase} {round_number} {name:18} {method.id:24} "
                                      f"{row['status']} {row.get('error', '')}", flush=True)
        (args.output_dir / "linux-archivers-host.json").write_text(
            json.dumps(receipt, indent=2, sort_keys=True) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()

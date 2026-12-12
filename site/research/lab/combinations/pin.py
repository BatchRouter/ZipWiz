"""Run a lab executable on one logical CPU and record build/environment identity."""

import argparse
import hashlib
import json
import platform
import subprocess
from pathlib import Path

import psutil


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--core", type=int, required=True)
    parser.add_argument("--meta", type=Path, required=True)
    parser.add_argument("binary", type=Path)
    parser.add_argument("arguments", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    exe = args.binary.resolve(strict=True)
    process = psutil.Process()
    original = process.cpu_affinity()
    metadata = {
        "os": platform.platform(), "architecture": platform.machine(),
        "processor": platform.processor(), "ram_bytes": psutil.virtual_memory().total,
        "physical_cores": psutil.cpu_count(logical=False), "logical_cores": psutil.cpu_count(),
        "affinity_logical_cpu": args.core, "binary_sha256": hashlib.sha256(exe.read_bytes()).hexdigest(),
        "rustc": subprocess.check_output(["rustc", "-Vv"], text=True).strip(),
        "cargo": subprocess.check_output(["cargo", "-V"], text=True).strip(),
        "python": platform.python_version(), "psutil": psutil.__version__,
    }
    with args.meta.open("x", encoding="utf-8") as out:
        json.dump(metadata, out, indent=2)
        out.write("\n")
    try:
        process.cpu_affinity([args.core])
        subprocess.run([exe, *args.arguments], check=True)
    finally:
        process.cpu_affinity(original)


if __name__ == "__main__":
    main()

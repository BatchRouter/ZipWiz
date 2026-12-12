"""Re-run the selected recipes per fixture with a new seed on one logical CPU."""

import argparse
import csv
import hashlib
import json
from pathlib import Path
import random
import subprocess
import tempfile

import psutil


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", required=True, type=Path)
    parser.add_argument("--lab", required=True, type=Path)
    parser.add_argument("--results", type=Path, default=Path("results"))
    args = parser.parse_args()
    root = args.results
    screen_host = json.loads((root / "matrix-host.json").read_text())
    if hashlib.sha256(args.lab.read_bytes()).hexdigest() != screen_host["binary_sha256"]:
        raise ValueError("confirmation executable differs from the screen")
    configs = json.loads((root / "finalists.json").read_text())
    cases = sorted(configs)
    random.Random(39047).shuffle(cases)
    process = psutil.Process()
    old_affinity = process.cpu_affinity()
    process.cpu_affinity([screen_host["affinity_logical_cpu"]])
    try:
        with (root / "confirmation.csv").open("x", encoding="utf-8", newline="") as out:
            writer = None
            with tempfile.TemporaryDirectory(prefix="zipwiz-confirm-") as work:
                for case in cases:
                    fragment = Path(work) / (case + ".csv")
                    subprocess.run([args.lab, "--root", args.root, "--cases", case,
                                    "--configs", ",".join(configs[case]), "--rounds", "7",
                                    "--warmups", "1", "--seed", "39047", "--out", fragment], check=True)
                    with fragment.open(newline="") as src:
                        reader = csv.DictReader(src)
                        if writer is None:
                            writer = csv.DictWriter(out, fieldnames=reader.fieldnames)
                            writer.writeheader()
                        writer.writerows(reader)
                        out.flush()
    finally:
        process.cpu_affinity(old_affinity)


if __name__ == "__main__":
    main()

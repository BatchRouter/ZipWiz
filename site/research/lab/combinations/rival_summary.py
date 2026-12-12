"""Verify disk-workflow trial coverage and summarize actual file-size and time ranges."""

import argparse
from collections import defaultdict
import csv
import json
from pathlib import Path
from statistics import median

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("raw", type=Path)
parser.add_argument("manifest", type=Path)
args = parser.parse_args()
methods = json.loads(args.raw.with_suffix(".json").read_text())
cases = {c["name"]: c for c in json.loads(args.manifest.read_text())["cases"]}
cells = defaultdict(list)
with args.raw.open(newline="") as src:
    for row in csv.DictReader(src):
        assert row["verified"] == "1"
        fixture = cases[row["case"]]
        assert (int(row["files"]), int(row["input_bytes"])) == (fixture["file_count"], fixture["raw_bytes"])
        cells[row["case"], row["method"]].append(row)
expected = {(case, tool) for case, tools in methods["methods"].items() for tool in tools}
assert set(cells) == expected

fields = ["case", "method", "archive_bytes", "pack_ms", "restore_ms", "pack_mib_s", "restore_mib_s",
          "pack_min_ms", "pack_max_ms", "restore_min_ms", "restore_max_ms", "distinct_sha256"]
dst = args.raw.with_name(args.raw.stem + "-summary.csv")
with dst.open("w", newline="", encoding="utf-8") as out:
    writer = csv.DictWriter(out, fieldnames=fields)
    writer.writeheader()
    for (case, method), rows in sorted(cells.items()):
        assert {(r["phase"], int(r["round"])) for r in rows} == (
            {("warmup", 0)} | {("measure", r) for r in range(1, methods["rounds"] + 1)})
        assert len(rows) == methods["rounds"] + 1
        measured = [r for r in rows if r["phase"] == "measure"]
        enc = [int(r["pack_ns"]) / 1e6 for r in measured]
        dec = [int(r["restore_ns"]) / 1e6 for r in measured]
        mb = cases[case]["raw_bytes"] / (1 << 20)
        writer.writerow(dict(zip(fields, [
            case, method, median(int(r["archive_bytes"]) for r in measured),
            median(enc), median(dec), mb * 1000 / median(enc), mb * 1000 / median(dec),
            min(enc), max(enc), min(dec), max(dec), len({r["archive_sha256"] for r in rows})])))
print(f"{len(cells)} filesystem workflow cells, {sum(map(len, cells.values()))} validated restores")

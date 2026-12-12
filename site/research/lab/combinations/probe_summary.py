"""Verify the repeated, byte-exact Blosc2 and Rust lane runs and tabulate medians."""

import csv
import statistics
from collections import defaultdict
from pathlib import Path
import sys


def summarize(root, stem, keys, size_column, expected_cells):
    with (root / f"{stem}.csv").open(encoding="utf-8-sig", newline="") as src:
        groups = defaultdict(list)
        for row in csv.DictReader(src):
            if row["verified"].lower() != "true":
                raise ValueError(f"{stem}: failed restore")
            groups[tuple(row[k] for k in keys)].append(row)
    if len(groups) != expected_cells:
        raise ValueError(f"{stem}: expected {expected_cells} fixture/recipe combinations")
    with (root / f"{stem}-summary.csv").open("w", encoding="utf-8", newline="") as out:
        writer = csv.writer(out)
        writer.writerow([*keys, "input_bytes", "encoded_bytes", "encode_ms", "decode_ms"])
        for key, trials in sorted(groups.items()):
            timed = [t for t in trials if t["phase"] == "measured"]
            if len(trials) != 8 or sorted(int(t["round"]) for t in timed) != list(range(1, 8)):
                raise ValueError(f"{key}: incomplete run")
            input_bytes, = {int(t["input_bytes"]) for t in trials}
            encoded_bytes, = {int(t[size_column]) for t in trials}
            medians_ms = [statistics.median(int(t[c]) for t in timed) / 1e6
                          for c in ("encode_ns", "decode_ns")]
            writer.writerow([*key, input_bytes, encoded_bytes, *medians_ms])


if __name__ == "__main__":
    results = Path(sys.argv[1])
    summarize(results, "specialist-blosc2", ["case", "codec", "clevel", "filter", "split_mode"],
              "encoded_bytes", 72)
    summarize(results, "lane-probe", ["fixture", "recipe"], "archive_bytes", 20)

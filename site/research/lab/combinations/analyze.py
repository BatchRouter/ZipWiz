"""Verify a complete screen, aggregate trials, and select reproducible follow-ups."""

import argparse
from collections import defaultdict
import csv
import json
from pathlib import Path
from statistics import median

ANCHOR = "path-solid-zstd3"
AUTO = "auto-sampled-v1"


def load_trials(path, expected, rounds, manifests):
    observed = defaultdict(list)
    with path.open(newline="", encoding="utf-8") as handle:
        for row in csv.DictReader(handle):
            case, config = row["case"], row["config"]
            if row["status"] != "ok" or row["error"]:
                raise ValueError(f"{case}/{config} failure: {row['error']}")
            if case not in expected or config not in expected[case]:
                raise ValueError(f"unregistered measurement {case}/{config}")
            nfiles, nbytes = manifests[case]
            assert (int(row["entries"]), int(row["input_bytes"])) == (nfiles, nbytes)
            assert all(int(row[k]) > 0 for k in ("archive_bytes", "encode_ns", "decode_ns"))
            observed[case, config].append(row)
    assert set(observed) == {(case, config) for case, ids in expected.items() for config in ids}
    for pair, rows in observed.items():
        assert sorted((r["phase"], int(r["round"])) for r in rows) == sorted(
            [("warmup", 1)] + [("measure", r) for r in range(1, rounds + 1)]), pair
        assert len({(r["archive_bytes"], r["archive_blake3"]) for r in rows}) == 1, pair
    return observed


def aggregate(observed):
    output = defaultdict(dict)
    for (case, config), records in observed.items():
        samples = [r for r in records if r["phase"] == "measure"]
        row = samples[0]
        size = int(row["input_bytes"])
        enc = median(int(r["encode_ns"]) for r in samples)
        dec = median(int(r["decode_ns"]) for r in samples)
        output[case][config] = {
            "case": case, "config": config, "entries": int(row["entries"]), "input_bytes": size,
            "archive_bytes": int(row["archive_bytes"]), "encode_ms": enc / 1e6,
            "decode_ms": dec / 1e6, "encode_mib_s": size / (1 << 20) / (enc / 1e9),
            "decode_mib_s": size / (1 << 20) / (dec / 1e9), "archive_blake3": row["archive_blake3"],
        }
    return output


def frontier(values, row):
    axes = ["archive_bytes", "encode_ms", "decode_ms"]
    return not any(all(other[k] <= row[k] for k in axes) and any(other[k] < row[k] for k in axes)
                   for other in values)


def select(case, by_id):
    values = list(by_id.values())
    smallest = min(values, key=lambda x: (x["archive_bytes"], x["encode_ms"], x["config"]))
    near = min((x for x in values if x["archive_bytes"] <= smallest["archive_bytes"] * 1.05),
               key=lambda x: (x["encode_ms"], x["archive_bytes"], x["config"]))
    picks = {smallest["config"], near["config"], AUTO, ANCHOR, "path-256k-zstd3"}
    extra = {
        "numeric": ["path-256k-zstd3-delta4-lag16-shuffle4", "path-256k-zstd3-shuffle4"],
        "silesia-sao": ["file-zstd3", "file-zstd3-sao-shuffle28-header28"],
        "versions": ["path-64k-zstd3-raw", "path-64k-zstd3-raw-dedup",
                     "path-cdc64k-zstd3-raw", "path-cdc64k-zstd3-raw-dedup"],
        "ripgrep": ["file-zstd3", "suffix-256k-zstd3"],
        "tiny-structured": ["file-zstd3", "path-solid-store"],
        "high-entropy": ["path-solid-store", "path-256k-zstd3-raw"],
    }
    picks.update(extra.get(case, []))
    missing = picks.difference(by_id)
    if missing:
        raise ValueError(f"unknown finalist configurations: {missing}")
    rivals = sorted({smallest["config"], AUTO})
    return sorted(picks), rivals


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--results", type=Path, default=Path("results"))
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--confirmation", action="store_true")
    mode.add_argument("--transfer", action="store_true")
    mode.add_argument("--scale", action="store_true")
    args = parser.parse_args()
    root = args.results
    manifest = ("transfer-fixtures.json" if args.transfer else
                "scale-fixtures.json" if args.scale else "fixtures.json")
    fixtures = json.loads((root / manifest).read_text())
    manifests = {c["name"]: (c["file_count"], sum(f["bytes"] for f in c["files"]))
                 for c in fixtures["cases"]}
    if args.scale:
        expected = {name: (root / "recipes.txt").read_text().splitlines() for name in manifests}
        data = load_trials(root / "scale.csv", expected, 3, manifests)
        filename = "scale-summary.csv"
    elif args.transfer:
        recipes = (root / "transfer-recipes.txt").read_text().splitlines()
        expected = {name: recipes for name in manifests}
        data = load_trials(root / "transfer.csv", expected, 7, manifests)
        filename = "transfer-summary.csv"
    elif args.confirmation:
        expected = json.loads((root / "finalists.json").read_text())
        data = load_trials(root / "confirmation.csv", expected, 7, manifests)
        filename = "confirmation-summary.csv"
    else:
        recipes = (root / "recipes.txt").read_text().splitlines()
        assert len(set(recipes)) == len(recipes) and len(recipes) >= 50
        expected = {name: recipes for name in manifests}
        data = load_trials(root / "screen.csv", expected, 3, manifests)
        filename = "screen-summary.csv"
    by_case = aggregate(data)
    picks, rivals = {}, {}
    with (root / filename).open("w", encoding="utf-8", newline="") as out:
        writer = None
        for case, by_id in sorted(by_case.items()):
            ordered = sorted(by_id.values(), key=lambda row: (row["archive_bytes"], row["config"]))
            for row in ordered:
                row["frontier"] = int(frontier(ordered, row))
                if writer is None:
                    writer = csv.DictWriter(out, fieldnames=row.keys())
                    writer.writeheader()
                writer.writerow(row)
            if not args.confirmation and not args.transfer and not args.scale:
                picks[case], rivals[case] = select(case, by_id)
    if not args.confirmation and not args.transfer and not args.scale:
        for name, mapping in [("finalists.json", picks), ("rival-picks.json", rivals)]:
            (root / name).write_text(json.dumps(mapping, indent=2) + "\n", encoding="utf-8")
    cells = sum(len(rows) for rows in by_case.values())
    print(f"{cells} verified case/config cells across {len(by_case)} cases")


if __name__ == "__main__":
    main()

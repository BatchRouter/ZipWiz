"""Verify that the final ZipWiz executable reproduces every timed native archive."""

import argparse
from collections import defaultdict
import csv
import json
from pathlib import Path
import subprocess
import tempfile

import psutil

from benchmark import CASES, file_hash, json_output, profiles, sample, smoke_zipwiz, verify_restore
from benchmark_fixtures import EXPECTED_TREES


MEASURED_BINARY_SHA256 = "61b9cf4c418f5da71ab9ccfbec1d68434f0e955be503a3c598f64f75f739e8dc"
ORIGINAL_RECEIPT_SHA256 = "dc2dbd26d278992ed066bec93213c15ac54b767489fa26f3353ff909d5a2f406"
TAGGED_RECEIPT_SHA256 = "9a73a4ec7dd7712522970527a38b9223b589230503289c0f3f2aa55c27fd5233"
RECEIPT_REPRESENTATIONS = {
    ORIGINAL_RECEIPT_SHA256: "original-windows-crlf",
    TAGGED_RECEIPT_SHA256: "v0.1.0-tagged-lf",
}


def receipt_identity(receipt):
    digest = file_hash(receipt)
    if digest not in RECEIPT_REPRESENTATIONS:
        raise ValueError("the timed receipt must match the pinned original or v0.1.0-tagged bytes")
    return digest, RECEIPT_REPRESENTATIONS[digest]


def load_expected(receipt):
    with receipt.open(encoding="utf-8-sig", newline="") as stream:
        native = [row for row in csv.DictReader(stream) if row["tool"] == "zipwiz"]
    groups = defaultdict(list)
    for row in native:
        groups[row["case"], row["method"]].append(row)
    methods = [profile.id for profile in profiles() if profile.tool == "zipwiz"]
    if set(groups) != {(case, method) for case in CASES for method in methods}:
        raise ValueError("the timed receipt lacks an expected native case and method")
    expected = {}
    for key, rows in groups.items():
        cases = {row["input_tree_sha256"] for row in rows}
        if cases != {EXPECTED_TREES[key[0]]}:
            raise ValueError("measured source tree identity differs")
        sizes = {int(row["archive_bytes"]) for row in rows if row["archive_bytes"]}
        hashes = {row["archive_sha256"] for row in rows if row["archive_sha256"]}
        verified = [row for row in rows if row["verified"] == "1"]
        if len(hashes) != 1 or len(sizes) != 1 or not verified:
            raise ValueError(f"{key} lacks a byte-stable, verified measured archive")
        size, = sizes
        sha256, = hashes
        if len(sha256) != 64:
            raise ValueError(f"{key} has an invalid archive digest")
        for row in verified:
            if (row["status"] != "ok" or row["restored_tree_sha256"] != EXPECTED_TREES[key[0]]
                    or row["matching_file_mtimes"] != row["file_count"]
                    or row["matching_directory_mtimes"] != row["directory_count"]):
                raise ValueError(f"{key} candidate restore lacks data or timestamp identity")
        expected[key] = (size, sha256)
    return expected


def compare(args):
    final = args.final_zipwiz.resolve(strict=True)
    final_hash = file_hash(final)
    if final_hash != args.expect_final_sha256.lower():
        raise ValueError("final ZipWiz executable differs from the requested SHA-256")
    host = json.loads(args.measured_host.read_text(encoding="utf-8"))
    candidate = host["tools"]["zipwiz"]
    if candidate["binary_sha256"] != MEASURED_BINARY_SHA256:
        raise ValueError("timed executable differs from the original measured build")
    measured_sha256, representation = receipt_identity(args.measured_receipt)
    expected = load_expected(args.measured_receipt)
    input_root = args.fixtures.resolve(strict=True)
    inputs = json.loads(args.manifest.read_text(encoding="utf-8"))["fixtures"]
    if args.out.exists():
        raise ValueError("identity receipt already exists")

    process = psutil.Process()
    original = process.cpu_affinity()
    if args.core not in original:
        raise ValueError("logical CPU is outside the process affinity")
    process.cpu_affinity([args.core])
    try:
        for case in CASES:
            digest, file_mtimes, directories, directory_mtimes = verify_restore(
                input_root / case, inputs[case], include_outer_dir=inputs[case]["file_count"] > 1
            )
            if digest != EXPECTED_TREES[case] or file_mtimes != inputs[case]["file_count"] or directories != directory_mtimes:
                raise ValueError(f"{case} fixture differs from the measured source files")
        version = subprocess.check_output([final, "--version"], text=True, timeout=20).strip()
        records = []
        with tempfile.TemporaryDirectory(prefix="zipwiz-final-identity-") as dirname:
            workspace = Path(dirname)
            smoke_zipwiz(final, workspace)
            for case in CASES:
                for profile in profiles():
                    if profile.tool != "zipwiz":
                        continue
                    wanted_size, wanted_hash = expected[case, profile.id]
                    with tempfile.TemporaryDirectory(dir=workspace) as temp:
                        result = sample(profile, input_root / case, inputs[case], final,
                                        Path(temp), timeout=args.timeout)
                    result.pop("create_ns", None)
                    result.pop("restore_ns", None)
                    match = (result.get("archive_bytes"), result.get("archive_sha256")) == (wanted_size, wanted_hash)
                    metadata = (result.get("matching_file_mtimes") == inputs[case]["file_count"]
                                and result.get("matching_directory_mtimes") == result.get("directory_count"))
                    identical = bool(result["verified"] and match and metadata)
                    records.append({
                        "case": case, "method": profile.id, "expected_archive_bytes": wanted_size,
                        "expected_archive_sha256": wanted_hash, **result,
                        "archive_bytes_identical": match, "all_timestamps_identical": metadata,
                        "identical": identical,
                    })
                    print(case, profile.id, "identical" if identical else result["status"], flush=True)
        json_output(args.out, {
            "measured_zipwiz_sha256": candidate["binary_sha256"],
            "final_zipwiz_sha256": final_hash,
            "final_zipwiz_version": version, "final_executable": final.name,
            "identity_build_label": args.build_label,
            "affinity_logical_cpu": args.core,
            "timeout_seconds_per_command": args.timeout,
            "measured_receipt_sha256": measured_sha256,
            "measured_receipt_canonical_sha256": ORIGINAL_RECEIPT_SHA256,
            "measured_receipt_representation": representation,
            "fixture_manifest_sha256": file_hash(args.manifest), "cases": records,
            **({"package_provenance": json.loads(args.provenance.read_text(encoding="utf-8-sig"))}
               if args.provenance else {}),
        })
        if not all(row["identical"] for row in records):
            raise SystemExit("one or more final native archives differed; see the identity receipt")
    finally:
        process.cpu_affinity(original)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--final-zwz", "--final-zipwiz", dest="final_zipwiz", metavar="ZWZ", type=Path,
                        required=True, help="shipped zwz executable to compare")
    for name in ("measured-receipt", "measured-host", "fixtures", "manifest", "out"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--expect-final-sha256", required=True)
    parser.add_argument("--build-label", required=True)
    parser.add_argument("--provenance", type=Path, help="verified CI or release package provenance JSON")
    parser.add_argument("--core", type=int, default=2)
    parser.add_argument("--timeout", type=int, default=180)
    args = parser.parse_args()
    if args.timeout < 1:
        parser.error("timeout must be positive")
    compare(args)


if __name__ == "__main__":
    main()

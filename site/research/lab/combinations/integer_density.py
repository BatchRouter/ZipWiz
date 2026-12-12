"""Verify and time the ZWINT integer codecs and a matched Blosc2 archive."""

import argparse
from collections import defaultdict
import csv
import hashlib
import json
import os
from pathlib import Path
import platform
import random
import statistics
import struct
import subprocess
import time

import psutil


CASES = {
    "dwd-hamburg": ("hamburg-01975-2010-2019.i32le", 8_414_208,
                    "ce43c003b634e4d1d11a52631735d8f3ab2680001434d7de43f88c98079b7f5d"),
    "numeric": ("telemetry.u32le", 16_777_216,
                "7d88a33f8fc6f084159e9d57c64c0ddf3d656aa8e147502e1265300b83f570c2"),
}
RUST_METHODS = ("plain-zstd16", "delta-varint-zstd16", "delta-bitpack128-zstd16",
                "delta-patched128-zstd16", "delta2-patched128-zstd16")
BLOSC_METHOD = "blosc2-bytedelta-split-clevel8"
METHODS = (*RUST_METHODS, BLOSC_METHOD)
FIELDS = ("case", "method", "phase", "round", "position", "input_bytes", "input_sha256",
          "archive_bytes", "encode_ns", "decode_ns", "verified")
ROUNDS = 3
WARMUPS = 1
BLOSC_SEED = 12345
RUST_SEED = 0xD045_F1E3_A960_8012
BLOCK_BYTES = 256 * 1024
HEADER = struct.Struct("<8sBIIH")
MAGIC = b"ZWINT\0\x01\0"
BLOSC_TAG = 128
DIGEST_BYTES = 32


def digest(value):
    return hashlib.sha256(value).digest()


def wrap(name, raw, chunk):
    filename = name.encode("utf-8")
    frame = HEADER.pack(MAGIC, BLOSC_TAG, len(raw), len(raw), len(filename)) + filename + chunk + digest(raw)
    return frame + digest(frame)


def unwrap(encoded, blosc2):
    frame = memoryview(encoded)
    if len(frame) < HEADER.size + 2 * DIGEST_BYTES or digest(frame[:-DIGEST_BYTES]) != frame[-DIGEST_BYTES:]:
        raise ValueError("invalid Blosc2 archive length or wire digest")
    magic, tag, raw_bytes, filtered_bytes, name_bytes = HEADER.unpack_from(frame)
    start = HEADER.size + name_bytes
    stop = len(frame) - 2 * DIGEST_BYTES
    if (magic != MAGIC or tag != BLOSC_TAG or not 0 < raw_bytes <= 32 * 1024 * 1024
            or raw_bytes % 16 or raw_bytes != filtered_bytes or not name_bytes or start > stop):
        raise ValueError("invalid Blosc2 archive header")
    name = bytes(frame[HEADER.size:start]).decode("utf-8")
    if name in {".", ".."} or any(char in name for char in "\0/\\"):
        raise ValueError("invalid Blosc2 filename")
    chunk = frame[start:stop]
    decoded_size, chunk_size, block_size = blosc2.get_cbuffer_sizes(chunk)
    if decoded_size != raw_bytes or chunk_size != len(chunk) or block_size != min(BLOCK_BYTES, raw_bytes):
        raise ValueError("invalid Blosc2 chunk extents")
    raw = blosc2.decompress2(chunk, nthreads=1)
    if len(raw) != raw_bytes or digest(raw) != frame[stop:stop + DIGEST_BYTES]:
        raise ValueError("decoded bytes failed Blosc2 archive digest")
    return name, raw


def load_cases(paths):
    raw = {}
    for case, (name, size, sha256) in CASES.items():
        path = paths[case].resolve(strict=True)
        data = path.read_bytes()
        if path.name != name or len(data) != size or digest(data).hex() != sha256:
            raise ValueError(f"{case} fixture differs from the frozen source")
        raw[case] = data
    return raw


def bench_rust(binary, paths, emit):
    arguments = [binary, *(arg for case in CASES for arg in (case, paths[case]))]
    with subprocess.Popen(arguments, stdout=subprocess.PIPE, text=True, encoding="utf-8") as child:
        reader = csv.DictReader(child.stdout)
        if tuple(reader.fieldnames) != FIELDS:
            raise ValueError("unexpected Rust receipt header")
        for row in reader:
            if row["method"] not in RUST_METHODS:
                raise ValueError("unknown Rust recipe")
            emit(row)
        if child.wait():
            raise RuntimeError(f"Rust benchmark exited with {child.returncode}")


def bench_blosc(raw, blosc2, params, emit):
    rng = random.Random(BLOSC_SEED)
    for round_id in range(WARMUPS + ROUNDS):
        phase = "warmup" if round_id == 0 else "measured"
        cases = list(CASES)
        rng.shuffle(cases)
        for position, case in enumerate(cases, 1 + len(RUST_METHODS) * len(CASES)):
            name, size, sha256 = CASES[case]
            source = raw[case]
            start = time.perf_counter_ns()
            archive = wrap(name, source, blosc2.compress2(source, cparams=params))
            encode_ns = time.perf_counter_ns() - start
            start = time.perf_counter_ns()
            restored_name, restored = unwrap(archive, blosc2)
            decode_ns = time.perf_counter_ns() - start
            if restored_name != name or restored != source:
                raise ValueError(f"Blosc2 did not restore {case} exactly")
            emit(dict(
                case=case, method=BLOSC_METHOD, phase=phase, round=round_id, position=position,
                input_bytes=size, input_sha256=sha256, archive_bytes=len(archive),
                encode_ns=encode_ns, decode_ns=decode_ns, verified=1,
            ))


def validate(records):
    grouped = defaultdict(list)
    positions = defaultdict(set)
    for record in records:
        case, method = record["case"], record["method"]
        _, size, sha256 = CASES[case]
        round_id = int(record["round"])
        position = int(record["position"])
        if (str(record["verified"]) != "1" or int(record["input_bytes"]) != size
                or record["input_sha256"] != sha256 or position in positions[round_id]
                or record["phase"] != ("warmup" if round_id == 0 else "measured")
                or min(int(record[key]) for key in ("archive_bytes", "encode_ns", "decode_ns")) <= 0):
            raise ValueError("invalid receipt row")
        grouped[case, method].append(record)
        positions[round_id].add(position)
    if set(grouped) != {(case, method) for case in CASES for method in METHODS}:
        raise ValueError("missing or unexpected benchmark pairs")
    for trials in grouped.values():
        if (sorted(int(row["round"]) for row in trials) != list(range(WARMUPS + ROUNDS))
                or len({int(row["archive_bytes"]) for row in trials}) != 1):
            raise ValueError("missing or inconsistent benchmark repeats")
    return grouped


def summarize(output, grouped):
    with output.open("x", encoding="utf-8", newline="") as sink:
        writer = csv.writer(sink)
        writer.writerow(("case", "method", "input_bytes", "archive_bytes", "encode_ns", "decode_ns", "measured_rounds"))
        for (case, method), trials in sorted(grouped.items()):
            measured = [row for row in trials if row["phase"] == "measured"]
            values = [statistics.median(int(row[key]) for row in measured)
                      for key in ("archive_bytes", "encode_ns", "decode_ns")]
            writer.writerow((case, method, CASES[case][1], *values, len(measured)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, required=True)
    parser.add_argument("--dwd", type=Path, required=True)
    parser.add_argument("--numeric", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True, help="new receipt filename prefix")
    parser.add_argument("--core", type=int, default=2)
    args = parser.parse_args()
    binary = args.bin.resolve(strict=True)
    receipt, summary, host = map(
        lambda suffix: Path(str(args.output) + suffix), (".csv", "-summary.csv", "-host.json")
    )
    if any(path.exists() for path in (receipt, summary, host)):
        parser.error("output already exists, choose a new prefix")
    process = psutil.Process()
    original = process.cpu_affinity()
    if args.core not in original:
        parser.error("logical CPU must be inside this process's affinity")
    process.cpu_affinity([args.core])
    try:
        os.environ["BLOSC_NTHREADS"] = "1"
        os.environ["NUMEXPR_NUM_THREADS"] = "1"
        import blosc2

        if blosc2.__version__ != "4.17.0":
            raise ValueError("reproduction uses the Python-Blosc2 4.17.0 wheel")
        blosc2.set_nthreads(1)
        filters = [blosc2.Filter.NOFILTER] * 4 + [blosc2.Filter.SHUFFLE, blosc2.Filter.BYTEDELTA]
        params = blosc2.CParams(
            codec=blosc2.Codec.ZSTD, clevel=8, typesize=16, nthreads=1, use_dict=False,
            blocksize=BLOCK_BYTES, splitmode=blosc2.SplitMode.ALWAYS_SPLIT,
            filters=filters, filters_meta=[0, 0, 0, 0, 0, 16],
        )
        paths = {"dwd-hamburg": args.dwd.resolve(), "numeric": args.numeric.resolve()}
        raw = load_cases(paths)
        zstd_version = subprocess.check_output([binary, "--zstd-version"], text=True).strip()
        rustc = subprocess.check_output(["rustc", "-Vv"], text=True).strip()
        _, blosc_zstd_version = blosc2.clib_info(blosc2.Codec.ZSTD)
        metadata = {
            "cases": {case: {"filename": name, "input_bytes": size, "input_sha256": sha256}
                      for case, (name, size, sha256) in CASES.items()},
            "platform": platform.platform(), "architecture": platform.machine(),
            "processor": platform.processor(), "python": platform.python_version(),
            "psutil": psutil.__version__, "affinity_logical_cpu": args.core,
            "warmups": WARMUPS, "rounds": ROUNDS, "methods": list(METHODS),
            "rust_seed": RUST_SEED, "blosc_seed": BLOSC_SEED, "rustc": rustc,
            "crate_binary_sha256": digest(binary.read_bytes()).hex(), "zstd_version": zstd_version,
            "rust_zstd_level": 16, "rust_packed_block_records": 128,
            "python_blosc2": blosc2.__version__, "c_blosc2": blosc2.blosclib_version,
            "blosc_zstd_version": blosc_zstd_version.decode("ascii"),
            "blosc_settings": {"codec": "ZSTD", "clevel": 8, "typesize": 16, "nthreads": 1,
                               "use_dict": False, "blocksize": BLOCK_BYTES,
                               "splitmode": "ALWAYS_SPLIT", "filters": [item.name for item in filters],
                               "filters_meta": [0, 0, 0, 0, 0, 16]},
            "envelope": {"magic_hex": MAGIC.hex(), "header_bytes": HEADER.size,
                         "wire_sha256_bytes": DIGEST_BYTES, "decoded_sha256_bytes": DIGEST_BYTES,
                         "filename_encoding": "UTF-8", "blosc_tag": BLOSC_TAG},
        }
        with host.open("x", encoding="utf-8") as sink:
            json.dump(metadata, sink, indent=2)
            sink.write("\n")
        records = []
        with receipt.open("x", encoding="utf-8", newline="") as sink:
            writer = csv.DictWriter(sink, fieldnames=FIELDS)
            writer.writeheader()

            def emit(row):
                writer.writerow(row)
                sink.flush()
                records.append(row)

            bench_rust(binary, paths, emit)
            bench_blosc(raw, blosc2, params, emit)
        summarize(summary, validate(records))
        print(f"{len(records)} verified trials in {receipt}", flush=True)
    finally:
        process.cpu_affinity(original)


if __name__ == "__main__":
    main()

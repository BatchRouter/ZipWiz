"""Time full-buffer Blosc2 chunk compression and byte-exact decompression.

Install the published Python-Blosc2 4.17.0 wheel and psutil 7.2.2:
https://pypi.org/project/blosc2/4.17.0/

The measured buffer includes the native chunk header, block offsets, and all
codec/filter data. It contains no archive path or separate integrity digest.
Compare its byte count with ZipWiz alongside this format difference. The
timings cover the Blosc2 API calls only and omit SHA-256, byte comparison,
filesystem access, and any archive metadata handling.

Choose a typesize that divides the source length. For interleaved data, use
the record width. The filter pipeline operates on whole records.

APIs and filter semantics:
https://blosc.org/python-blosc2/reference/low_level.html
https://blosc.org/python-blosc2/reference/storage.html
https://blosc.org/python-blosc2/reference/autofiles/low_level/blosc2.Filter.html
https://blosc.org/posts/bytedelta-enhance-compression-toolset/
"""

import argparse
import csv
import hashlib
import os
import platform
import random
import sys
from pathlib import Path
from time import perf_counter_ns

import psutil


FIELDS = (
    "phase", "round", "sequence", "seed", "cpu", "case", "filename",
    "input_bytes", "input_sha256", "typesize", "codec", "clevel", "filter",
    "split_mode", "requested_block_bytes", "actual_block_bytes",
    "encoded_bytes", "encode_ns", "decode_ns", "encode_mib_s", "decode_mib_s",
    "verified", "error", "python_blosc2", "c_blosc2", "codec_library",
    "codec_library_version", "python", "platform",
)


def parse():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", nargs=3, action="append", required=True,
                        metavar=("ID", "TYPESIZE", "FILE"))
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--core", type=int, required=True)
    parser.add_argument("--block-size", type=int, default=256 * 1024)
    parser.add_argument("--warmups", type=int, default=1)
    parser.add_argument("--rounds", type=int, default=7)
    parser.add_argument("--seed", type=int, default=12345)
    args = parser.parse_args()
    if args.rounds < 1 or args.warmups < 0 or args.block_size < 1:
        parser.error("require positive rounds and block size, and nonnegative warmups")
    if len({case_id for case_id, _, _ in args.case}) != len(args.case):
        parser.error("case IDs must be unique")
    try:
        args.case = [
            (case_id, int(typesize), Path(filename))
            for case_id, typesize, filename in args.case
        ]
    except ValueError:
        parser.error("typesize must be an integer")
    if any(not (1 <= typesize <= 255) for _, typesize, _ in args.case):
        parser.error("typesize must be between 1 and 255")
    return args


def schemes(blosc2, typesize, block_size):
    f = blosc2.Filter
    pipelines = [
        ("none", [], []),
        ("shuffle", [f.SHUFFLE], [0]),
        ("bitshuffle", [f.BITSHUFFLE], [0]),
        ("delta-xor-shuffle", [f.DELTA, f.SHUFFLE], [0, 0]),
        ("shuffle-bytedelta", [f.SHUFFLE, f.BYTEDELTA], [0, typesize]),
    ]
    split_auto = blosc2.SplitMode.AUTO_SPLIT
    split_always = blosc2.SplitMode.ALWAYS_SPLIT
    codecs = [(blosc2.Codec.LZ4, 1), (blosc2.Codec.ZSTD, 3), (blosc2.Codec.ZSTD, 8)]
    for codec, level in codecs:
        library, version = blosc2.clib_info(codec)
        library, version = library.decode("ascii"), version.decode("ascii")
        for filter_name, filters, meta in pipelines:
            splits = [split_auto, split_always] if filter_name == "shuffle-bytedelta" else [split_auto]
            padding = 6 - len(filters)
            for split in splits:
                options = blosc2.CParams(
                    codec=codec, clevel=level, typesize=typesize, nthreads=1,
                    blocksize=block_size, splitmode=split,
                    filters=[f.NOFILTER] * padding + filters,
                    filters_meta=[0] * padding + meta,
                )
                yield options, {
                    "codec": codec.name.lower(), "clevel": level,
                    "filter": filter_name, "split_mode": split.name.lower(),
                    "codec_library": library, "codec_library_version": version,
                }


def measure(blosc2, parameters, raw):
    result = {"verified": False}
    try:
        start = perf_counter_ns()
        encoded = blosc2.compress2(raw, cparams=parameters)
        encode_ns = perf_counter_ns() - start
        result.update(
            encoded_bytes=len(encoded), encode_ns=encode_ns,
            encode_mib_s=len(raw) * 1e9 / (1024 * 1024 * max(1, encode_ns)),
        )
        raw_size, size, actual_block = blosc2.get_cbuffer_sizes(encoded)
        result["actual_block_bytes"] = actual_block
        if raw_size != len(raw) or size != len(encoded):
            raise ValueError("chunk header lengths disagree with the actual buffers")
        start = perf_counter_ns()
        restored = blosc2.decompress2(encoded, nthreads=1)
        decode_ns = perf_counter_ns() - start
        result.update(
            decode_ns=decode_ns,
            decode_mib_s=len(raw) * 1e9 / (1024 * 1024 * max(1, decode_ns)),
        )
        if restored != raw:
            raise ValueError("restored bytes differ")
        result["verified"] = True
    except (RuntimeError, ValueError) as error:
        result["error"] = str(error)
    return result


def run(args, blosc2):
    cases = []
    for case_id, typesize, path in args.case:
        raw = path.read_bytes()
        if not raw or len(raw) % typesize:
            raise SystemExit(f"{case_id} must contain a nonempty whole number of records")
        details = {
            "case": case_id, "filename": path.name, "typesize": typesize,
            "input_bytes": len(raw), "input_sha256": hashlib.sha256(raw).hexdigest(),
        }
        cases.append((raw, details, list(schemes(blosc2, typesize, args.block_size))))

    tools = {
        "seed": args.seed, "cpu": args.core, "requested_block_bytes": args.block_size,
        "python_blosc2": blosc2.__version__, "c_blosc2": blosc2.blosclib_version,
        "python": platform.python_version(), "platform": platform.platform(),
    }
    rng = random.Random(args.seed)
    failures = 0
    sequence = 0
    with args.out.open("x", encoding="utf-8", newline="") as output:
        writer = csv.DictWriter(output, fieldnames=FIELDS)
        writer.writeheader()
        for phase, rounds in [("warmup", args.warmups), ("measured", args.rounds)]:
            for repetition in range(1, rounds + 1):
                order = rng.sample(cases, len(cases))
                for raw, details, options in order:
                    for parameters, scheme in rng.sample(options, len(options)):
                        sequence += 1
                        metrics = measure(blosc2, parameters, raw)
                        failures += not metrics["verified"]
                        writer.writerow({
                            **tools, **details, **scheme, **metrics,
                            "phase": phase, "round": repetition, "sequence": sequence,
                        })
                output.flush()
    print(f"{sequence} samples, {failures} failed checks, {args.out}")
    return int(failures > 0)


def main():
    args = parse()
    process = psutil.Process()
    original = process.cpu_affinity()
    if args.core not in original:
        raise SystemExit(f"logical CPU {args.core} is outside this process's affinity")
    process.cpu_affinity([args.core])
    try:
        # Pin the process before loading the native library.
        os.environ["BLOSC_NTHREADS"] = "1"
        os.environ["NUMEXPR_NUM_THREADS"] = "1"
        import blosc2

        blosc2.set_nthreads(1)
        return run(args, blosc2)
    finally:
        process.cpu_affinity(original)


if __name__ == "__main__":
    sys.exit(main())

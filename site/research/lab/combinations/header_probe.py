"""Measure reversible file-table replacements on frozen lab archives.

Run with Python 3.11+ and zstandard==0.25.0. Use psutil for --core.
Only the path/length table is recoded. Each variant contains an 8-byte magic
with the probe version, the original one-byte flags and four-byte LE entry
count, a one-byte method, the decoded and stored table lengths (unsigned
base-128 varints), the stored table, and the original frame and digest bytes
through EOF. The probe magic implies the original lab magic. Lengths refer
to the method's own table representation, before and after Zstandard.

The fixed table uses LE u32 path lengths and u64 file lengths. The varint
table uses varint path and file lengths. The prefix table starts each entry
with a varint for the common byte-prefix length with the previous path, then
stores the remaining path bytes in the varint representation. The first
entry has an empty previous path. Each Zstandard option uses one standard
level-3 frame without a dictionary. The two original digests cover the
reconstructed archive, including its original table.

Comparing a separate table frame here keeps the existing data frame fixed.
This size-only study does not implement a seekable index or measure latency.
"""

import argparse
import csv
import hashlib
import io
import os
from pathlib import Path
import struct
import subprocess
import tempfile

import zstandard as zstd


LAB_MAGIC = b"ZWLAB\0\x01\0"
PROBE_MAGIC = b"ZWHP\0\x01\0\0"
CONFIG = "path-solid-zstd3"
LAB_PREFIX = struct.Struct("<8sBI")
PROBE_PREFIX = struct.Struct("<8sBIB")
FRAME_PREFIX = struct.Struct("<BBQQ")
DIGEST_BYTES = 64
PATH_LENGTH = struct.Struct("<I")
FILE_LENGTH = struct.Struct("<Q")
METHODS = (
    ("stored-fixed", "fixed", False),
    ("stored-varints", "varints", False),
    ("stored-prefix", "prefix", False),
    ("zstd3-fixed", "fixed", True),
    ("zstd3-varints", "varints", True),
    ("zstd3-prefix", "prefix", True),
)


def take(stream, length):
    value = stream.read(length)
    if len(value) != length:
        raise ValueError("truncated archive or table")
    return value


def varint(number):
    result = bytearray()
    while number >= 128:
        result.append((number & 127) | 128)
        number >>= 7
    result.append(number)
    return result


def read_varint(stream):
    number = 0
    for shift in range(0, 64, 7):
        byte = take(stream, 1)[0]
        number |= (byte & 127) << shift
        if byte < 128:
            if number.bit_length() > 64:
                break
            return number
    raise ValueError("varint exceeds the supported unsigned 64-bit range")


def read_fixed(stream, count):
    entries = []
    for _ in range(count):
        path_length, = PATH_LENGTH.unpack(take(stream, PATH_LENGTH.size))
        path = take(stream, path_length)
        length, = FILE_LENGTH.unpack(take(stream, FILE_LENGTH.size))
        entries.append((path, length))
    return entries


def shared_prefix(previous, path):
    for index, (left, right) in enumerate(zip(previous, path)):
        if left != right:
            return index
    return min(len(previous), len(path))


def compact_table(entries, use_prefix):
    result = bytearray()
    previous = b""
    for path, length in entries:
        prefix = shared_prefix(previous, path) if use_prefix else 0
        if use_prefix:
            result.extend(varint(prefix))
        suffix = path[prefix:]
        result.extend(varint(len(suffix)))
        result.extend(suffix)
        result.extend(varint(length))
        previous = path
    return bytes(result)


def expand_table(table, count, use_prefix):
    stream = io.BytesIO(table)
    previous = b""
    fixed = bytearray()
    for _ in range(count):
        prefix = read_varint(stream) if use_prefix else 0
        if prefix > len(previous):
            raise ValueError("path prefix exceeds the previous path")
        suffix = take(stream, read_varint(stream))
        path = previous[:prefix] + suffix
        length = read_varint(stream)
        fixed.extend(PATH_LENGTH.pack(len(path)))
        fixed.extend(path)
        fixed.extend(FILE_LENGTH.pack(length))
        previous = path
    if stream.read(1):
        raise ValueError("bytes remain after the final table entry")
    return bytes(fixed)


def rebuild(wrapper):
    stream = io.BytesIO(wrapper)
    magic, flags, count, method = PROBE_PREFIX.unpack(take(stream, PROBE_PREFIX.size))
    if magic != PROBE_MAGIC or method >= len(METHODS):
        raise ValueError("unrecognized probe wrapper")
    decoded_length = read_varint(stream)
    stored_length = read_varint(stream)
    payload = take(stream, stored_length)
    _, representation, compressed = METHODS[method]
    if compressed:
        if zstd.frame_content_size(payload) != decoded_length:
            raise ValueError("Zstandard frame size disagrees with table length")
        table = zstd.ZstdDecompressor().decompress(payload, allow_extra_data=False)
    else:
        table = payload
    if len(table) != decoded_length:
        raise ValueError("decoded table length mismatch")
    if representation != "fixed":
        table = expand_table(table, count, representation == "prefix")
    return LAB_PREFIX.pack(LAB_MAGIC, flags, count) + table + stream.read()


def file_hash(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def manifest(directory):
    return {
        path.relative_to(directory).as_posix().encode(): (path.stat().st_size, file_hash(path))
        for path in directory.rglob("*") if path.is_file()
    }


def manifest_hash(reference):
    digest = hashlib.sha256()
    for path, (length, sha256) in sorted(reference.items()):
        digest.update(PATH_LENGTH.pack(len(path)))
        digest.update(path)
        digest.update(FILE_LENGTH.pack(length))
        digest.update(bytes.fromhex(sha256))
    return digest.hexdigest()


def run_lab(lab, *args):
    flags = subprocess.BELOW_NORMAL_PRIORITY_CLASS if os.name == "nt" else 0
    subprocess.run([lab, *args], check=True, creationflags=flags)


def run_fixture(lab, lab_hash, fixture, scratch):
    reference = manifest(fixture)
    input_size = sum(length for length, _ in reference.values())
    input_archive = scratch / "input.zwz"
    run_lab(lab, "create", CONFIG, fixture, input_archive)
    original = input_archive.read_bytes()
    stream = io.BytesIO(original)
    magic, flags, count = LAB_PREFIX.unpack(take(stream, LAB_PREFIX.size))
    if magic != LAB_MAGIC or flags != 0:
        raise ValueError("expected a plain lab v1 archive")
    entries = read_fixed(stream, count)
    if entries != sorted((path, length) for path, (length, _) in reference.items()):
        raise ValueError(f"archive table disagrees with source manifest for {fixture.name}")
    table = original[LAB_PREFIX.size:stream.tell()]
    tail = stream.read()
    if input_size:
        codec, transform, raw, coded = FRAME_PREFIX.unpack_from(tail)
        if ((codec, transform, raw) != (1, 0, input_size)
                or coded + FRAME_PREFIX.size + DIGEST_BYTES != len(tail)):
            raise ValueError("expected one untransformed Zstandard frame and the original digests")
    elif len(tail) != DIGEST_BYTES:
        raise ValueError("expected just the original digests for a zero-byte archive")
    meta = {
        "case": fixture.name,
        "config": CONFIG,
        "entries": count,
        "input_bytes": input_size,
        "source_manifest_sha256": manifest_hash(reference),
        "frozen_binary_sha256": lab_hash,
        "original_sha256": hashlib.sha256(original).hexdigest(),
        "original_archive_bytes": len(original),
        "original_table_bytes": len(table),
        "unchanged_tail_bytes": len(tail),
        "python_zstandard": zstd.__version__,
        "libzstd": ".".join(map(str, zstd.ZSTD_VERSION)),
    }

    def receipt(method, prefix_size, table_size, stored_size, archive):
        return dict(meta, method=method, envelope_bytes=prefix_size,
                    decoded_table_bytes=table_size, stored_table_bytes=stored_size,
                    archive_bytes=len(archive), archive_sha256=hashlib.sha256(archive).hexdigest(),
                    verified=1)

    rows = [receipt("original", LAB_PREFIX.size, len(table), len(table), original)]
    tables = {"fixed": table, "varints": compact_table(entries, False),
              "prefix": compact_table(entries, True)}
    compressor = zstd.ZstdCompressor(level=3, threads=0, write_content_size=True)
    for number, (name, representation, compressed) in enumerate(METHODS):
        edited = tables[representation]
        stored = compressor.compress(edited) if compressed else edited
        prefix = (PROBE_PREFIX.pack(PROBE_MAGIC, flags, count, number)
                  + varint(len(edited)) + varint(len(stored)))
        wrapper = prefix + stored + tail
        rebuilt = rebuild(wrapper)
        if rebuilt != original:
            raise ValueError(f"{fixture.name}/{name} failed to reconstruct original archive")
        rows.append(receipt(name, len(prefix), len(edited), len(stored), wrapper))

    # All variants reconstruct these identical bytes. Extract this common
    # reconstructed archive once and verify every file against the source.
    rebuilt_path = scratch / "rebuilt.zwz"
    rebuilt_path.write_bytes(rebuilt)
    restored = scratch / "restored"
    run_lab(lab, "extract", rebuilt_path, restored)
    if manifest(restored) != reference:
        raise ValueError(f"restored tree mismatch for {fixture.name}")
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--lab", required=True, type=Path)
    parser.add_argument("--expect-lab-sha256", required=True)
    parser.add_argument("--fixture", required=True, action="append", type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--core", type=int)
    args = parser.parse_args()
    if args.core is not None:
        import psutil

        proc = psutil.Process()
        proc.cpu_affinity([args.core])
        proc.nice(psutil.BELOW_NORMAL_PRIORITY_CLASS if os.name == "nt" else 10)
    lab = args.lab.resolve(strict=True)
    lab_hash = file_hash(lab)
    if lab_hash != args.expect_lab_sha256.lower():
        parser.error("frozen lab SHA-256 mismatch")
    fixtures = [path.resolve(strict=True) for path in args.fixture]
    if len({path.name for path in fixtures}) != len(fixtures) or not all(p.is_dir() for p in fixtures):
        parser.error("fixture directories must exist and have distinct names")

    rows = []
    for fixture in fixtures:
        with tempfile.TemporaryDirectory(prefix="zipwiz-header-") as temp:
            rows.extend(run_fixture(lab, lab_hash, fixture, Path(temp)))
    with args.out.open("x", newline="", encoding="utf-8") as sink:
        writer = csv.DictWriter(sink, fieldnames=rows[0].keys())
        writer.writeheader()
        writer.writerows(rows)


if __name__ == "__main__":
    main()

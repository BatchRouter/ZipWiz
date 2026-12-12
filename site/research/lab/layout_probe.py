"""Reproduce the ripgrep layout size experiment with Python 3 and libzstd."""

import argparse
import ctypes
import hashlib
import io
import tarfile
from pathlib import Path, PurePosixPath


SNAPSHOT_SHA256 = "0e815611527b663310e024ea73e0672c8f6a4fa277207037affad1d8905f515c"


def load_zstd(library):
    lib = ctypes.CDLL(library)
    ptr, size = ctypes.c_void_p, ctypes.c_size_t
    for name, result, args in (
        ("ZSTD_versionString", ctypes.c_char_p, []),
        ("ZSTD_compressBound", size, [size]),
        ("ZSTD_compress", size, [ptr, size, ptr, size, ctypes.c_int]),
        ("ZSTD_decompress", size, [ptr, size, ptr, size]),
        ("ZSTD_isError", ctypes.c_uint, [size]),
    ):
        function = getattr(lib, name)
        function.restype = result
        function.argtypes = args
    return lib


def frame_bytes(lib, data, level):
    compressed = ctypes.create_string_buffer(lib.ZSTD_compressBound(len(data)))
    size = lib.ZSTD_compress(compressed, len(compressed), data, len(data), level)
    if lib.ZSTD_isError(size):
        raise RuntimeError("compression failed")
    restored = ctypes.create_string_buffer(len(data))
    count = lib.ZSTD_decompress(restored, len(data), compressed, size)
    if lib.ZSTD_isError(count) or count != len(data) or restored.raw != data:
        raise RuntimeError("frame did not round-trip")
    return size


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("snapshot", type=Path)
    parser.add_argument("libzstd", help="Path or system library name for libzstd")
    args = parser.parse_args()
    snapshot = args.snapshot.read_bytes()
    if hashlib.sha256(snapshot).hexdigest() != SNAPSHOT_SHA256:
        parser.error("unexpected source archive SHA-256")
    with tarfile.open(fileobj=io.BytesIO(snapshot), mode="r:gz") as archive:
        files = [(entry.name, archive.extractfile(entry).read())
                 for entry in archive if entry.isfile()]
    lib = load_zstd(args.libzstd)
    print("libzstd", lib.ZSTD_versionString().decode("ascii"))
    print("regular files", len(files), "input bytes", sum(len(data) for _, data in files))
    path_sorted = sorted(files)
    extension_sorted = sorted(files, key=lambda x: (PurePosixPath(x[0]).suffix, x[0]))
    print("layout,level,frame_count,compressed_payload_bytes")
    for layout, ordered in (("per_file", path_sorted), ("path", path_sorted),
                            ("suffix_then_path", extension_sorted)):
        stream = b"".join(data for _, data in ordered)
        if layout == "per_file":
            groups = [(layout, [data for _, data in ordered])]
        else:
            groups = []
            for block in (64 << 10, 256 << 10, 1 << 20, len(stream)):
                frames = [stream[start:start + block] for start in range(0, len(stream), block)]
                groups.append((f"{layout}_{block}", frames))
        for label, frames in groups:
            for level in (1, 3, 9):
                compressed = sum(frame_bytes(lib, frame, level) for frame in frames)
                print(f"{label},{level},{len(frames)},{compressed}")


if __name__ == "__main__":
    main()

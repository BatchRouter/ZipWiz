from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import platform
import random
import statistics
import subprocess
import tempfile
import time
import zipfile

import psutil

HERE = Path(__file__).resolve().parent
TAR = Path(os.environ["SystemRoot"]) / "System32" / "tar.exe"
FIXED_EPOCH = 1704067200
REPEATS = 7
CONFIGS = {
    "zip-store": ("zip", ["--format=zip", "--options", "zip:compression=store"]),
    "zip-deflate-1": ("zip", ["--format=zip", "--options", "zip:compression-level=1"]),
    "tar-gzip-1": ("tar.gz", ["--format=ustar", "-z", "--options", "gzip:compression-level=1,gzip:!timestamp"]),
    "tar-zstd-1": ("tar.zst", ["--format=ustar", "--zstd", "--options", "zstd:compression-level=1"]),
}


def shake(label, length):
    return hashlib.shake_256(label.encode("ascii")).digest(length)


def payloads(case):
    if case == "tiny":
        for i in range(768):
            shard = f"shard-{i % 24:02}"
            service = ["queue", "worker", "router", "store"][i % 4]
            event = shake(f"event-{i}", 12).hex()
            text = "".join(
                f"2024-01-01T12:{(i+k) % 60:02}:{k*7:02}Z service={service} "
                f"event={event} node=host-{i % 12:02} key={i*8+k:06} state=ready\n"
                for k in range(8)
            )
            yield f"{shard}/event-{i:04}.log", text.encode("ascii")
        return

    for i in range(12):
        text = "".join(
            f'{{"schema":1,"id":{i*4096+k:06},"worker":"node-{(i+k) % 64:02}",'
            f'"channel":"sync","event":"idle","payload":"{shake(f"log-{i}-{k}", 16).hex()}"}}\n'
            for k in range(4096)
        )
        stable_dictionary = shake(f"base-{i % 2}", 262144)
        sample_head = shake(f"variant-{i}", 262144)
        yield f"app/log-{i:02}.jsonl", text.encode("ascii")
        yield f"assets/payload-{i:02}.bin", sample_head + stable_dictionary
        yield f"media/opaque-{i:02}.bin", shake(f"opaque-{i}", 1048576)


def make_source(case, source):
    for name, data in payloads(case):
        full_path = source / name
        full_path.parent.mkdir(parents=True, exist_ok=True)
        full_path.write_bytes(data)
        os.utime(full_path, (FIXED_EPOCH, FIXED_EPOCH))


def sha256_file(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def manifest(root):
    return [
        {"path": p.relative_to(root).as_posix(), "bytes": p.stat().st_size, "sha256": sha256_file(p)}
        for p in sorted(root.rglob("*"), key=lambda p: p.relative_to(root).as_posix())
        if p.is_file()
    ]


def archive_metadata(archive):
    result = {"archive_bytes": archive.stat().st_size, "sha256": sha256_file(archive)}
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive) as z:
            infos = z.infolist()
            compressed_payload = sum(info.compress_size for info in infos)
            result.update({
                "zip_coded_payload_bytes": compressed_payload,
                "zip_container_bytes": archive.stat().st_size - compressed_payload,
                "zip_methods": dict(Counter(info.compress_type for info in infos)),
            })
    return result


def timed(argv):
    start = time.perf_counter_ns()
    run = subprocess.run(argv, capture_output=True, check=True, timeout=60)
    if run.stderr:
        raise RuntimeError(run.stderr.decode(errors="replace"))
    return (time.perf_counter_ns() - start) / 1e6


def run_case(case, parent):
    with tempfile.TemporaryDirectory(prefix=f"scratch-{case}-", dir=parent) as tmp:
        work = Path(tmp)
        source = work / "source"
        make_source(case, source)
        expected = manifest(source)
        serialized = (json.dumps(expected, indent=2, sort_keys=True) + "\n").encode("ascii")
        (HERE / f"{case}-manifest.json").write_bytes(serialized)
        file_list = work / "files.txt"
        file_list.write_bytes(("\n".join(record["path"] for record in expected) + "\n").encode("ascii"))
        src_args = ["-C", str(source), "-T", str(file_list)]
        store = work / "control.tar"
        timed([str(TAR), "-cf", str(store), "--format=ustar", *src_args])
        uncompressed_tar_bytes = store.stat().st_size
        store.unlink()
        result = {
            "input_bytes": sum(item["bytes"] for item in expected),
            "files": len(expected),
            "manifest_sha256": hashlib.sha256(serialized).hexdigest(),
            "uncompressed_tar_bytes": uncompressed_tar_bytes,
            "samples": [],
        }
        order_rng = random.Random(20261212)
        for rep in range(REPEATS + 1):
            order = list(CONFIGS)
            order_rng.shuffle(order)
            for name in order:
                ext, flags = CONFIGS[name]
                archive = work / f"{rep}-{name}.{ext}"
                create_ms = timed([str(TAR), "-cf", str(archive), *flags, *src_args])
                metadata = archive_metadata(archive)
                with tempfile.TemporaryDirectory(prefix="restored-", dir=work) as extracted:
                    restore_ms = timed([str(TAR), "-xf", str(archive), "-C", extracted])
                    observed = manifest(Path(extracted))
                    if observed != expected:
                        raise ValueError(f"{case}/{name}/{rep} source and restored files differ")
                archive.unlink()
                result["samples"].append({"rep": rep, "warmup": rep == 0, "name": name,
                    "create_ms": create_ms, "restore_ms": restore_ms,
                    "files_sha256_verified": True, **metadata})
        result["summaries"] = {}
        for name in CONFIGS:
            samples = [row for row in result["samples"] if not row["warmup"] and row["name"] == name]
            result["summaries"][name] = {
                "create_median_ms": round(statistics.median(row["create_ms"] for row in samples), 2),
                "restore_median_ms": round(statistics.median(row["restore_ms"] for row in samples), 2),
                "create_range_ms": [round(x, 2) for x in (min(row["create_ms"] for row in samples), max(row["create_ms"] for row in samples))],
                "restore_range_ms": [round(x, 2) for x in (min(row["restore_ms"] for row in samples), max(row["restore_ms"] for row in samples))],
                "archive_bytes": sorted({row["archive_bytes"] for row in samples}),
                "distinct_archive_hashes": len({row["sha256"] for row in samples}),
                **{k: samples[0][k] for k in ("zip_coded_payload_bytes", "zip_container_bytes", "zip_methods") if k in samples[0]},
            }
        return result


def main():
    process = psutil.Process()
    initial_affinity = process.cpu_affinity()
    # Windows inherits the parent process affinity mask by default at CreateProcess time.
    cpu = initial_affinity[-1]
    result = {
        "os": platform.platform(),
        "processor": platform.processor(),
        "python": platform.python_version(),
        "psutil": psutil.__version__,
        "archiver": subprocess.check_output([TAR, "--version"], text=True).strip(),
        "archiver_sha256": sha256_file(TAR),
        "compression_configs": CONFIGS,
        "affinity_logical_cpu": cpu,
        "process_policy": "single CPU; default libarchive Zstd uses zero compression worker threads",
        "repeats": REPEATS,
        "archive_cache": "warm; filesystem, no fsync or cache flush; includes Windows process startup",
        "cases": {},
    }
    try:
        process.cpu_affinity([cpu])
        for case in ("tiny", "mixed"):
            result["cases"][case] = run_case(case, HERE)
    finally:
        process.cpu_affinity(initial_affinity)
    (HERE / "results.json").write_text(json.dumps(result, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(json.dumps({case: {k: v for k, v in data.items() if k != "samples"} for case, data in result["cases"].items()}, indent=2))


if __name__ == "__main__":
    main()

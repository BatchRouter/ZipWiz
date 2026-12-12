"""Create an isolated, reproducible corpus for the ZipWiz combination screen."""

import argparse
import bz2
import hashlib
import io
import json
import os
from pathlib import Path, PureWindowsPath
import re
import struct
import tarfile
from urllib.request import urlopen


FIXED_MTIME = 1577836800  # 2020-01-01T00:00:00Z
RIPGREP_COMMIT = "4649aa9700619f94cf9c66876e9549d83420e16c"
SILESIA = "https://sun.aei.polsl.pl/~sdeor"
SOURCE_PINS = {
    "ripgrep.tar.gz": {
        "url": f"https://codeload.github.com/BurntSushi/ripgrep/tar.gz/{RIPGREP_COMMIT}",
        "source": f"https://github.com/BurntSushi/ripgrep/tree/{RIPGREP_COMMIT}",
        "commit": RIPGREP_COMMIT,
        "license": "MIT OR Unlicense (upstream LICENSE-MIT and UNLICENSE)",
        "download_bytes": 582_616,
        "download_sha256": "0e815611527b663310e024ea73e0672c8f6a4fa277207037affad1d8905f515c",
    },
    "dickens.bz2": {
        "url": f"{SILESIA}/corpus/dickens.bz2",
        "source": f"{SILESIA}/index.php?page=silesia",
        "license": "Underlying Dickens works are public domain in the US. See Project Gutenberg terms.",
        "license_url": "https://www.gutenberg.org/policy/license.html",
        "download_bytes": 2_799_528,
        "download_sha256": "d4ed75f38f2e84e7ee61497cca0eb547937d8cc2991ee22e5775d6ad0b6fc85e",
        "raw_bytes": 10_192_446,
        "raw_sha256": "b24c37886142e11d0ee687db6ab06f936207aa7f2ea1fd1d9a36763c7a507e6a",
        "published_raw_md5": "88334708559f6db57d79096bc0aca07e",
    },
    "samba.bz2": {
        "url": f"{SILESIA}/corpus/samba.bz2",
        "source": f"{SILESIA}/index.php?page=silesia",
        "license": "Samba 2.2.3a, see bundled GPLv2 COPYING and component notices (including LGPLv2 COPYING.LIB).",
        "download_bytes": 4_549_790,
        "download_sha256": "aeb137a6cae5174963dc218498d4fa1adeb8b6081f5eee470dac72cad433edae",
        "raw_bytes": 21_606_400,
        "raw_sha256": "93ba07bc44d8267789c1d911992f40b089ffa2140b4a160fac11ccae9a40e7b2",
        "published_raw_md5": "154eaea7ea70e89f6339ff0abf4112ca",
    },
    "sao.bz2": {
        "url": f"{SILESIA}/corpus/sao.bz2",
        "source": f"{SILESIA}/index.php?page=silesia",
        "license": "Publicly downloadable benchmark data. No separate license is listed for this Silesia copy.",
        "data_origin": "https://heasarc.gsfc.nasa.gov/w3browse/star-catalog/sao.html",
        "download_bytes": 4_940_524,
        "download_sha256": "99eb682a310de9a0f1426e988bcc16b3ed024fa732100e3b6c727d45f6949075",
        "raw_bytes": 7_251_944,
        "raw_sha256": "c2d0ea2cc59d4c21b7fe43a71499342a00cbe530a1d5548770e91ecd6214adcc",
        "published_raw_md5": "79e95a22e18cd82b7e42bf91b380d30b",
    },
}


def download(name, cache):
    pin = SOURCE_PINS[name]
    cached = cache / name if cache else None
    if cached is not None and cached.exists():
        with cached.open("rb") as source:
            data = source.read(pin["download_bytes"] + 1)
    else:
        with urlopen(pin["url"], timeout=45) as source:
            data = source.read(pin["download_bytes"] + 1)
    if len(data) != pin["download_bytes"] or hashlib.sha256(data).hexdigest() != pin["download_sha256"]:
        raise ValueError(f"{name}: downloaded bytes do not match pin")
    return data


def write_file(root, relative, payload):
    path = root / relative
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("xb") as output:
        output.write(payload)


def make_ripgrep(root, packed):
    top = f"ripgrep-{RIPGREP_COMMIT}"
    with tarfile.open(fileobj=io.BytesIO(packed), mode="r:gz") as archive:
        if archive.pax_headers.get("comment") != RIPGREP_COMMIT:
            raise ValueError("ripgrep archive has an unexpected embedded Git commit")
        paths = set()
        count = 0
        for member in archive:
            parts = member.name.split("/")
            if parts[0] != top or any(
                not re.fullmatch(r"[A-Za-z0-9._+@-]+", part)
                or part in (".", "..")
                or part.endswith(".")
                or PureWindowsPath(part).is_reserved()
                for part in parts[1:]
            ):
                raise ValueError(f"unexpected ripgrep archive path {member.name!r}")
            folded = member.name.casefold()
            if folded in paths:
                raise ValueError(f"colliding ripgrep archive path {member.name!r}")
            paths.add(folded)
            if member.isdir():
                continue
            if member.issym() and parts[1:] == ["HomebrewFormula"] and member.linkname == "pkg/brew":
                continue
            if not member.isfile() or len(parts) < 2:
                raise ValueError(f"unexpected ripgrep archive member {member.name!r}")
            with archive.extractfile(member) as source:
                write_file(root, "/".join(parts[1:]), source.read())
            count += 1
        if count != 212:
            raise ValueError(f"expected 212 ripgrep regular files, found {count}")


def make_silesia(root, name, packed):
    pin = SOURCE_PINS[f"{name}.bz2"]
    raw = bz2.decompress(packed)
    if len(raw) != pin["raw_bytes"] or hashlib.sha256(raw).hexdigest() != pin["raw_sha256"]:
        raise ValueError(f"Silesia {name}: raw bytes do not match pin")
    if hashlib.md5(raw, usedforsecurity=False).hexdigest() != pin["published_raw_md5"]:
        raise ValueError(f"Silesia {name}: raw bytes do not match upstream MD5")
    write_file(root, name, raw)


def pseudo_bytes(label, count):
    return hashlib.shake_256(f"zipwiz-combination-v1/{label}".encode("ascii")).digest(count)


def make_numeric(root):
    rows = 1 << 20
    noise = pseudo_bytes("telemetry", rows * 2)
    record = struct.Struct("<IIII")
    data = bytearray(rows * record.size)
    counter, status, walk = 0xFFFFF349, 0x80000010, 0x01000000
    for row in range(rows):
        counter = (counter + 97 + (noise[2 * row] & 3)) & 0xFFFFFFFF
        phase = row & 8191
        triangle = min(phase, 8192 - phase)
        smooth = 0x03080000 + 19 * triangle + (noise[2 * row] & 31)
        if row % 127 == 0:
            status ^= 1 << (noise[2 * row + 1] & 31)
        walk += (noise[2 * row + 1] & 15) - 7
        record.pack_into(data, row * record.size, counter, smooth, status, walk)
    write_file(root, "telemetry.u32le", data)


def json_bytes(record):
    return (json.dumps(record, sort_keys=True, separators=(",", ":"), ensure_ascii=True) + "\n").encode("ascii")


def asset_record(name, kind, payload):
    encoded_name = name.encode("ascii")
    return struct.pack("<BBI", kind, len(encoded_name), len(payload)) + encoded_name + payload


def make_versions(root):
    products = ("desktop", "gateway", "worker", "cli")
    for product in products:
        sections = []
        for slot in range(44):
            key = f"{product}/resource/{slot:02d}"
            size = 10_241 + (slot * 1543 % 16_117)
            if slot % 5 == 0:
                template = json_bytes({"component": product, "resource": slot, "retry_ms": 400, "cache": "persistent"})
                payload = (template * (size // len(template) + 1))[:size]
            else:
                payload = pseudo_bytes(key, size)
            sections.append((f"resource-{slot:02d}", slot % 5, payload))
        for generation in range(1, 5):
            if generation > 1:
                key = f"{product}/release/{generation}"
                insertion_size = 1009 + generation * 2243 + len(product) * 13
                sections.insert(3 + generation, (f"added-{generation}", 1, pseudo_bytes(key, insertion_size)))
                slot = 22 + generation
                name, kind, previous = sections[slot]
                offset = 3059 + generation * 71
                patch = pseudo_bytes(key + "/patch", 911 + 31 * generation)
                sections[slot] = (name, kind, previous[:offset] + patch + previous[offset + len(patch):])
            release = f"release-{generation:02d}"
            manifest = {
                "format": "asset-pack/1",
                "product": product,
                "release": generation,
                "assets": [name for name, _, _ in sections],
            }
            contents = b"ZWFIXPACK\x01" + struct.pack("<II", generation, len(sections))
            contents += b"".join(asset_record(*section) for section in sections)
            write_file(root, f"{release}/{product}/assets.pack", contents)
            write_file(root, f"{release}/{product}/bundle.json", json_bytes(manifest))
            if product in ("desktop", "gateway") and generation in (2, 4):
                write_file(root, f"mirror/{product}/{release}.bin", contents)


def make_high_entropy(root, downloads):
    write_file(root, "backup/audit.log", downloads["dickens.bz2"])
    write_file(root, "release/sources.tar.gz", downloads["ripgrep.tar.gz"])
    write_file(root, "capture/camera.raw", pseudo_bytes("camera", 1_600_013))
    write_file(root, "capture/keyframe.bin", pseudo_bytes("keyframe", 800_011))
    repeated_text = b'{"camera":"north","encoding":"sensor-raw","status":"ready"}\n' * 2033
    write_file(root, "assets/preview.png", repeated_text)
    write_file(root, "README.txt", b"Generated mixed-content archive benchmark.\n")


def make_tiny(root):
    services = ("api", "cache", "ingest", "queue", "scheduler", "search")
    for site_id in range(18):
        for slot in range(48):
            site = f"site-{site_id:02d}"
            service = services[(site_id + slot // 3) % len(services)]
            instance = f"{service}-{site_id * 48 + slot:04d}"
            unique = pseudo_bytes(instance, 8).hex()
            relative = f"{site}/{instance}"
            format_choice = slot % 3
            if format_choice == 0:
                record = {
                    "source": f"{instance}.{site}.example.invalid", "deployment": unique,
                    "event": "health_check", "service": service, "attempt": 1 + slot % 7,
                    "checks": ["disk", "network", "dependency"], "site": site,
                }
                write_file(root, relative + ".json", json_bytes(record))
            elif format_choice == 1:
                record = f"""service: {service}
environment: staging
replicas: {1 + slot % 5}
instance: {instance}
deployment: {unique}
checks:
  timeout_ms: {1800 + site_id * 31 + slot}
  interval_s: 30
  readiness: /ready
"""
                write_file(root, relative + ".yml", record.encode("ascii"))
            else:
                labels = f'instance="{instance}",site="{site}",service="{service}"'
                record = f"""# TYPE job_requests_total counter
job_requests_total{{{labels},code="200"}} {site_id * 1013 + slot * 37}
job_requests_total{{{labels},code="503"}} {(site_id + slot) % 9}
# TYPE job_workers gauge
job_workers{{{labels}}} {2 + slot % 6}
"""
                write_file(root, relative + ".prom", record.encode("ascii"))


def update_tree_digest(digest, relative, data):
    path = relative.encode("utf-8")
    digest.update(struct.pack("<I", len(path)))
    digest.update(path)
    digest.update(struct.pack("<Q", len(data)))
    digest.update(data)


def describe_case(root, origin, all_cases_digest):
    files = []
    digest = hashlib.sha256()
    for path in sorted(root.rglob("*"), key=lambda entry: entry.relative_to(root).as_posix().encode("utf-8")):
        if not path.is_file():
            continue
        relative = path.relative_to(root).as_posix()
        data = path.read_bytes()
        files.append({"path": relative, "bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()})
        update_tree_digest(digest, relative, data)
        update_tree_digest(all_cases_digest, f"{root.name}/{relative}", data)
    return {
        "name": root.name,
        "origin": origin,
        "file_count": len(files),
        "raw_bytes": sum(file["bytes"] for file in files),
        "path_order_tree_sha256": digest.hexdigest(),
        "files": files,
    }


def set_times(root):
    for directory, _, filenames in os.walk(root, topdown=False):
        for filename in filenames:
            path = Path(directory) / filename
            path.chmod(0o644)
            os.utime(path, (FIXED_MTIME, FIXED_MTIME))
        path = Path(directory)
        path.chmod(0o755)
        os.utime(path, (FIXED_MTIME, FIXED_MTIME))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path, help="new data directory whose parent already exists")
    parser.add_argument("--manifest", type=Path, help="new JSON manifest outside the data root")
    parser.add_argument("--cache", type=Path, help="optionally read any already downloaded archives from this directory")
    args = parser.parse_args()
    root = args.root.resolve()
    manifest = (args.manifest or root.with_name(root.name + "-manifest.json")).resolve()
    if root.exists() or manifest.exists() or manifest.is_relative_to(root):
        parser.error("data root and manifest must be new paths, with the manifest outside the data root")
    if not root.parent.is_dir() or not manifest.parent.is_dir():
        parser.error("data root and manifest parent directories must already exist")

    downloads = {name: download(name, args.cache) for name in SOURCE_PINS}
    root.mkdir()
    make_ripgrep(root / "ripgrep", downloads["ripgrep.tar.gz"])
    for name in ("dickens", "samba", "sao"):
        make_silesia(root / f"silesia-{name}", name, downloads[f"{name}.bz2"])
    make_numeric(root / "numeric")
    make_versions(root / "versions")
    make_high_entropy(root / "high-entropy", downloads)
    make_tiny(root / "tiny-structured")

    origins = {
        "high-entropy": ["generated", "dickens.bz2", "ripgrep.tar.gz"],
        "numeric": ["generated"],
        "ripgrep": ["ripgrep.tar.gz"],
        "silesia-dickens": ["dickens.bz2"],
        "silesia-samba": ["samba.bz2"],
        "silesia-sao": ["sao.bz2"],
        "tiny-structured": ["generated"],
        "versions": ["generated"],
    }
    digest = hashlib.sha256()
    cases = [describe_case(root / case, origins[case], digest) for case in sorted(origins)]
    inventory = {
        "schema_version": 1,
        "mtime_unix_seconds": FIXED_MTIME,
        "sources": SOURCE_PINS,
        "file_count": sum(case["file_count"] for case in cases),
        "raw_bytes": sum(case["raw_bytes"] for case in cases),
        "path_order_tree_sha256": digest.hexdigest(),
        "cases": cases,
    }
    set_times(root)
    with manifest.open("x", encoding="utf-8", newline="\n") as output:
        json.dump(inventory, output, indent=2, sort_keys=True)
        output.write("\n")
    for case in cases:
        print(case["name"], case["file_count"], case["raw_bytes"], case["path_order_tree_sha256"])
    print("total", inventory["file_count"], inventory["raw_bytes"], inventory["path_order_tree_sha256"])
    print(f"data directory {root}\nmanifest {manifest}")


if __name__ == "__main__":
    main()

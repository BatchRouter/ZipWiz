"""Prepare the two public validation cases for the preset combination checks."""

import argparse
import csv
from datetime import datetime, timedelta
import hashlib
import io
import json
from pathlib import Path, PureWindowsPath
import re
import struct
import tarfile
from urllib.request import urlopen
import zipfile

from fixtures import FIXED_MTIME, describe_case, set_times, write_file


ZSTD = "https://github.com/meta/zstd"
RELEASE_PINS = (
    (
        "v1.5.5", "63779c798237346c2b245c546c40b72a5a5913fe",
        2_388_459, "52f5e9fe50c75feda969686b29d28791ac430bc33e85c35bc9fb02d1a1b891e3",
        614, 7_953_158,
    ),
    (
        "v1.5.6", "794ea1b0afca0f020f4e57b6732332231fb23c70",
        2_426_851, "33eaa5611d330dbc037e32554521d4e4a8edf2358df7d9b74d586c510a4bcec6",
        634, 8_249_254,
    ),
    (
        "v1.5.7", "f8745da6ff1ad1e7bab384bd1f9d742439278e99",
        2_453_329, "4b0bd1f0cfb25e61b9103c35f27395530ff5b4c0d2513a00fd745849e85ea52c",
        637, 8_354_806,
    ),
)
DWD = "https://opendata.dwd.de/climate_environment/CDC/observations_germany/climate/10_minutes/air_temperature"
WEATHER_ARCHIVE = "10minutenwerte_TU_01975_20100101_20191231_hist.zip"
WEATHER_MEMBER = "produkt_zehn_min_tu_20100101_20191231_01975.txt"
WEATHER_PIN = {
    "url": f"{DWD}/historical/{WEATHER_ARCHIVE}",
    "station": "01975 Hamburg-Fuhlsbüttel",
    "publisher": "Deutscher Wetterdienst, Climate Data Center",
    "license": "CC BY 4.0",
    "license_url": "https://creativecommons.org/licenses/by/4.0/",
    "source": f"{DWD}/DESCRIPTION_obsgermany_climate_10min_air_temperature_en.pdf",
    "download_bytes": 5_409_527,
    "download_sha256": "c50c44a13f4ffa807ceaf816f56d35f1348902ec617a05de0f55c9b239931a76",
    "member": WEATHER_MEMBER,
    "member_bytes": 37_863_488,
    "member_sha256": "8350ce8d2a53f0bc6e80072cacfbe8d8b0bbbc3f16191b86ec2eefcee3ca0dd6",
}


def verified_source(name, pin, cache):
    cached = cache / name if cache else None
    if cached is not None and cached.exists():
        with cached.open("rb") as source:
            data = source.read(pin["download_bytes"] + 1)
    else:
        with urlopen(pin["url"], timeout=45) as source:
            data = source.read(pin["download_bytes"] + 1)
    if len(data) != pin["download_bytes"] or hashlib.sha256(data).hexdigest() != pin["download_sha256"]:
        raise ValueError(f"{name}: source length or SHA-256 differs from the pin")
    return data


def write_release(path, packed, pin):
    top = f"zstd-{pin['commit']}"
    expected_links = {"tests/cli-tests/bin/unzstd", "tests/cli-tests/bin/zstdcat"}
    seen_links = set()
    seen_paths = set()
    count = total = 0
    with tarfile.open(fileobj=io.BytesIO(packed), mode="r:gz") as archive:
        if archive.pax_headers.get("comment") != pin["commit"]:
            raise ValueError(f"{path.name}: embedded Git commit mismatch")
        for member in archive:
            parts = member.name.split("/")
            if parts[0] != top or any(
                not re.fullmatch(r"[A-Za-z0-9._+@-]+", part)
                or part in (".", "..")
                or part.endswith(".")
                or PureWindowsPath(part).is_reserved()
                for part in parts[1:]
            ):
                raise ValueError(f"unexpected release archive path {member.name!r}")
            relative = "/".join(parts[1:])
            folded = relative.casefold()
            if folded in seen_paths:
                raise ValueError(f"colliding release archive path {member.name!r}")
            seen_paths.add(folded)
            if member.isdir():
                continue
            if member.issym() and relative in expected_links and member.linkname == "zstd":
                seen_links.add(relative)
                continue
            if not member.isfile() or not relative:
                raise ValueError(f"unexpected release archive member {member.name!r}")
            with archive.extractfile(member) as source:
                write_file(path, relative, source.read())
            count += 1
            total += member.size
    if count != pin["regular_file_count"] or total != pin["regular_file_bytes"] or seen_links != expected_links:
        raise ValueError(f"{path.name}: release inventory mismatch")


def tenths(field):
    value = field.strip()
    if value == "-999":
        return -9990
    if not re.fullmatch(r"-?\d+\.\d", value, flags=re.ASCII):
        raise ValueError(f"unexpected measurement representation: {value!r}")
    return int(value.replace(".", ""))


def write_weather(root, packed):
    with zipfile.ZipFile(io.BytesIO(packed)) as archive:
        if archive.namelist() != [WEATHER_MEMBER]:
            raise ValueError("unexpected DWD archive inventory")
        source_bytes = archive.read(WEATHER_MEMBER)
    if (
        len(source_bytes) != WEATHER_PIN["member_bytes"]
        or hashlib.sha256(source_bytes).hexdigest() != WEATHER_PIN["member_sha256"]
    ):
        raise ValueError("DWD observation file differs from the pinned source member")

    measurements = ("PP_10", "TT_10", "TM5_10", "RF_10")
    fields = ("STATIONS_ID", "MESS_DATUM", "QN", *measurements, "TD_10", "eor")
    start = datetime(2010, 1, 1)
    stop = datetime(2020, 1, 1)
    step = timedelta(minutes=10)
    expected_records = (stop - start) // step
    record = struct.Struct("<iiii")
    payload = bytearray(expected_records * record.size)
    missing = [0] * len(measurements)

    with io.TextIOWrapper(io.BytesIO(source_bytes), encoding="ascii", newline="") as text:
        rows = csv.reader(text, delimiter=";")
        if tuple(field.strip() for field in next(rows)) != fields:
            raise ValueError("unexpected DWD field order")
        current = start
        for offset, row in enumerate(rows):
            if (
                len(row) != len(fields)
                or row[0].strip() != "1975"
                or row[1] != current.strftime("%Y%m%d%H%M")
                or row[-1] != "eor"
                or current >= stop
            ):
                raise ValueError(f"unexpected station, timestamp or row end in DWD observation {offset + 1}")
            values = [tenths(field) for field in row[3:7]]
            for channel, value in enumerate(values):
                missing[channel] += value == -9990
            record.pack_into(payload, offset * record.size, *values)
            current += step
        if current != stop:
            raise ValueError("incomplete DWD date range")

    write_file(root, "hamburg-01975-2010-2019.i32le", payload)
    return {
        "record_count": expected_records,
        "record_bytes": record.size,
        "encoding": "4 two's-complement little-endian int32 values per row, observed decimal values times 10",
        "first_timestamp_utc": start.isoformat() + "Z",
        "last_timestamp_utc": (stop - step).isoformat() + "Z",
        "sample_interval_seconds": 600,
        "missing_source_value": -999,
        "missing_encoded_value": -9990,
        "channels": [
            {"field": field, "source_unit": unit, "missing_rows": count}
            for field, unit, count in zip(measurements, ("hPa", "deg C", "deg C", "%"), missing)
        ],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path, help="new validation data directory whose parent already exists")
    parser.add_argument("--manifest", type=Path, help="new JSON manifest outside the data root")
    parser.add_argument("--cache", type=Path, help="read available source archives from this directory")
    args = parser.parse_args()
    root = args.root.resolve()
    manifest = (args.manifest or root.with_name(root.name + "-manifest.json")).resolve()
    if root.exists() or manifest.exists() or manifest.is_relative_to(root):
        parser.error("data root and manifest must be new paths, with the manifest outside the data root")
    if not root.parent.is_dir() or not manifest.parent.is_dir():
        parser.error("data root and manifest parent directories must already exist")

    release_sources = {}
    for version, commit, nbytes, sha256, regular_count, regular_bytes in RELEASE_PINS:
        release_sources[f"zstd-{version}.tar.gz"] = {
            "url": f"https://codeload.github.com/meta/zstd/tar.gz/{commit}",
            "source": f"{ZSTD}/releases/tag/{version}",
            "version": version,
            "commit": commit,
            "license": "BSD-3-Clause OR GPL-2.0-only (upstream LICENSE and COPYING, see component notices)",
            "download_bytes": nbytes,
            "download_sha256": sha256,
            "regular_file_count": regular_count,
            "regular_file_bytes": regular_bytes,
        }
    sources = {**release_sources, WEATHER_ARCHIVE: WEATHER_PIN}
    downloads = {name: verified_source(name, pin, args.cache) for name, pin in sources.items()}

    root.mkdir()
    numeric = write_weather(root / "dwd-hamburg", downloads[WEATHER_ARCHIVE])
    for name, pin in release_sources.items():
        write_release(root / "zstd-releases" / pin["version"], downloads[name], pin)
    digest = hashlib.sha256()
    cases = [
        describe_case(root / "dwd-hamburg", [WEATHER_ARCHIVE], digest),
        describe_case(root / "zstd-releases", list(release_sources), digest),
    ]
    cases[0]["measurement_layout"] = numeric
    inventory = {
        "schema_version": 1,
        "purpose": "validation for preset mechanisms, reserved from screening and tuning",
        "mtime_unix_seconds": FIXED_MTIME,
        "sources": sources,
        "file_count": sum(case["file_count"] for case in cases),
        "raw_bytes": sum(case["raw_bytes"] for case in cases),
        "path_order_tree_sha256": digest.hexdigest(),
        "cases": cases,
    }
    set_times(root)
    with manifest.open("x", encoding="utf-8", newline="\n") as output:
        json.dump(inventory, output, ensure_ascii=True, indent=2, sort_keys=True)
        output.write("\n")
    for case in cases:
        print(case["name"], case["file_count"], case["raw_bytes"], case["path_order_tree_sha256"])
    print("total", inventory["file_count"], inventory["raw_bytes"], inventory["path_order_tree_sha256"])
    print(f"data directory {root}\nmanifest {manifest}")


if __name__ == "__main__":
    main()

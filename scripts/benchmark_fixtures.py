"""Reproduce the fixed public product-benchmark inputs."""

import argparse
import csv
from datetime import datetime, timedelta
from decimal import Decimal
import hashlib
import io
import json
import os
from pathlib import Path, PurePosixPath, PureWindowsPath
import shutil
import struct
import tarfile
from urllib.request import urlopen
import zipfile


FIXED_MTIME = 1_577_836_800
EXPECTED_TREES = {
    "ripgrep": "a4774eb2b25cf8c57dcbfdde2afd5a249fcdaa0146d47f12fbd024455f3968dd",
    "dwd-hamburg": "baba2f90f29d4be6df53580d3d0c548e2bedc1e7337b685d881fb1a2c0878f16",
    "curl": "63b07ecb6d7f9c42d9a88805cbbdaeca95614381bf1701d53fa9098dc99be1ac",
    "nushell": "765bf76e772744cd56faa86d4781f8da28ab679a8bbcbcc97f4d1ea20a78423f",
}
ROOT_SOURCE = {
    "ripgrep": {
        "label": "ripgrep 14.1.1", "repository": "BurntSushi/ripgrep",
        "commit": "4649aa9700619f94cf9c66876e9549d83420e16c",
        "archive": "ripgrep-14.1.1.tar.gz", "archive_bytes": 582_616,
        "archive_sha256": "0e815611527b663310e024ea73e0672c8f6a4fa277207037affad1d8905f515c",
        "expected_files": 212, "expected_bytes": 3_025_946,
        "omit_symlinks": ["HomebrewFormula"],
        "partition": "development", "license": "MIT or Unlicense",
    },
    "curl": {
        "label": "curl 8.12.1", "repository": "curl/curl",
        "commit": "57495c64871d18905a0941db9196ef90bafe9a29",
        "archive": "curl-8.12.1.tar.gz", "archive_bytes": 3_464_188,
        "archive_sha256": "0c7df3d2730de54d3e8eaa557c04ba60c5b68dab7a3904afd45b8de2bb72dc47",
        "expected_files": 4_050, "expected_bytes": 17_582_818,
        "omit_symlinks": [], "partition": "holdout", "license": "curl license",
    },
    "nushell": {
        "label": "Nushell 0.102.0", "repository": "nushell/nushell",
        "commit": "1aa2ed1947a0b891398558fcf4e4289849cc5a1d",
        "archive": "nushell-0.102.0.tar.gz", "archive_bytes": 3_376_600,
        "archive_sha256": "eb5205538fe800765621c8cf38f2d75b88904b984e388118596e9c611a296686",
        "expected_files": 1_925, "expected_bytes": 12_196_714,
        "omit_symlinks": ["tests/fixtures/completions/test_a_symlink"],
        "partition": "holdout", "license": "MIT",
    },
}
DWD = "https://opendata.dwd.de/climate_environment/CDC/observations_germany/climate/10_minutes/air_temperature"
WEATHER = {
    "label": "Hamburg-Fuhlsbüttel 2010–2019, four-channel projection",
    "publisher": "Deutscher Wetterdienst, Climate Data Center",
    "archive": "10minutenwerte_TU_01975_20100101_20191231_hist.zip",
    "archive_bytes": 5_409_527,
    "archive_sha256": "c50c44a13f4ffa807ceaf816f56d35f1348902ec617a05de0f55c9b239931a76",
    "source_member": "produkt_zehn_min_tu_20100101_20191231_01975.txt",
    "source_member_bytes": 37_863_488,
    "source_member_sha256": "8350ce8d2a53f0bc6e80072cacfbe8d8b0bbbc3f16191b86ec2eefcee3ca0dd6",
    "filename": "hamburg-01975-2010-2019.i32le",
    "expected_files": 1, "expected_bytes": 8_414_208,
    "output_sha256": "ce43c003b634e4d1d11a52631735d8f3ab2680001434d7de43f88c98079b7f5d",
    "partition": "development",
    "license": "CC BY 4.0", "license_url": "https://creativecommons.org/licenses/by/4.0/",
    "documentation": f"{DWD}/DESCRIPTION_obsgermany_climate_10min_air_temperature_en.pdf",
}


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def read_source(pin, url, cache):
    local = cache / pin["archive"] if cache else None
    with local.open("rb") if local and local.is_file() else urlopen(url, timeout=60) as stream:
        raw = stream.read(pin["archive_bytes"] + 1)
    if len(raw) != pin["archive_bytes"] or sha256(raw) != pin["archive_sha256"]:
        raise ValueError(f"{pin['archive']} differs from its pinned length or SHA-256")
    return raw


def portable(path):
    forbidden = set('<>:"\\|?*')
    return (path not in {"", ".", ".."} and path[-1] not in {" ", "."}
            and not any(char in forbidden or ord(char) < 32 for char in path)
            and not PureWindowsPath(path).is_reserved())


def write_source_tree(target, data, pin):
    expected_root = pin["repository"].split("/")[1] + "-" + pin["commit"]
    seen = set()
    skipped = []
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
        members = archive.getmembers()
        if archive.pax_headers.get("comment") != pin["commit"]:
            raise ValueError(f"{target.name} source archive Git identity differs")
        for member in members:
            parts = PurePosixPath(member.name).parts
            if not parts or parts[0] != expected_root or any(not portable(part) for part in parts[1:]):
                raise ValueError(f"unsafe or unexpected fixture member {member.name!r}")
            if member.isdir():
                continue
            path = PurePosixPath(*parts[1:]).as_posix()
            folded = path.casefold()
            if folded in seen:
                raise ValueError(f"case-insensitive fixture path collision at {path}")
            seen.add(folded)
            if member.issym():
                skipped.append(path)
                continue
            if not member.isfile() or path == ".":
                raise ValueError(f"unsupported fixture member {path}")
            output = target / path
            output.parent.mkdir(parents=True, exist_ok=True)
            with archive.extractfile(member) as source, output.open("xb") as sink:
                shutil.copyfileobj(source, sink)
            if os.name != "nt":
                output.chmod(0o755 if member.mode & 0o111 else 0o644)
    if sorted(skipped) != sorted(pin["omit_symlinks"]):
        raise ValueError(f"{target.name} symlink inventory differs from its pin")


def encode_weather(target, data):
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        raw = archive.read(WEATHER["source_member"])
    if len(raw) != WEATHER["source_member_bytes"] or sha256(raw) != WEATHER["source_member_sha256"]:
        raise ValueError("the DWD observations differ from their pin")
    record_format = struct.Struct("<iiii")
    start = datetime(2010, 1, 1)
    stop = datetime(2020, 1, 1)
    step = timedelta(minutes=10)
    fields = ("STATIONS_ID", "MESS_DATUM", "QN", "PP_10", "TT_10", "TM5_10", "RF_10", "TD_10", "eor")
    output = bytearray(WEATHER["expected_bytes"])
    with io.TextIOWrapper(io.BytesIO(raw), encoding="ascii", newline="") as source:
        rows = csv.reader(source, delimiter=";")
        if tuple(field.strip() for field in next(rows)) != fields:
            raise ValueError("DWD CSV field order differs")
        current = start
        for index, row in enumerate(rows):
            if (len(row) != len(fields) or row[0].strip() != "1975" or row[-1] != "eor"
                    or current >= stop or row[1] != current.strftime("%Y%m%d%H%M")):
                raise ValueError(f"DWD observation {index + 1} differs from the expected timeline")
            values = [Decimal(field.strip()) * 10 for field in row[3:7]]
            if any(value != int(value) for value in values):
                raise ValueError("DWD observation exceeds one decimal place")
            record_format.pack_into(output, index * record_format.size, *(int(value) for value in values))
            current += step
        if current != stop or sha256(output) != WEATHER["output_sha256"]:
            raise ValueError("the four-channel projection differs from its published SHA-256")
    (target / WEATHER["filename"]).write_bytes(output)


def inventory(root):
    files = []
    tree = hashlib.sha256()
    total = 0
    for path in sorted(root.rglob("*"), key=lambda item: item.relative_to(root).as_posix().encode("utf-8")):
        if path.is_symlink() or path.is_junction():
            raise ValueError(f"linked fixture path: {path.name}")
        if not path.is_file():
            continue
        relative = path.relative_to(root).as_posix()
        relative_bytes = relative.encode("utf-8")
        data = path.read_bytes()
        files.append({"path": relative, "bytes": len(data), "sha256": sha256(data)})
        tree.update(struct.pack("<I", len(relative_bytes)))
        tree.update(relative_bytes)
        tree.update(struct.pack("<Q", len(data)))
        tree.update(data)
        total += len(data)
    return {"file_count": len(files), "raw_bytes": total,
            "path_order_tree_sha256": tree.hexdigest(), "files": files}


def fix_times(root):
    for path in reversed(sorted(root.rglob("*"), key=lambda item: len(item.parts))):
        os.utime(path, (FIXED_MTIME, FIXED_MTIME))
    os.utime(root, (FIXED_MTIME, FIXED_MTIME))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="a new fixture directory")
    parser.add_argument("--manifest", type=Path, required=True, help="new manifest outside the fixture directory")
    parser.add_argument("--cache", type=Path, help="optional directory of pinned source downloads")
    args = parser.parse_args()
    output = args.output.resolve()
    manifest = args.manifest.resolve()
    if output.exists() or manifest.exists() or manifest.is_relative_to(output):
        parser.error("output and manifest must be new, and the manifest must be outside the output directory")

    output.mkdir()
    cases = {}
    for case, pin in sorted(ROOT_SOURCE.items()):
        root = output / case
        root.mkdir()
        url = f"https://codeload.github.com/{pin['repository']}/tar.gz/{pin['commit']}"
        write_source_tree(root, read_source(pin, url, args.cache), pin)
        fix_times(root)
        cases[case] = {"source": dict(pin, url=url), **inventory(root)}
    root = output / "dwd-hamburg"
    root.mkdir()
    url = f"{DWD}/historical/{WEATHER['archive']}"
    encode_weather(root, read_source(WEATHER, url, args.cache))
    fix_times(root)
    cases[root.name] = {"source": dict(WEATHER, url=url), **inventory(root)}
    for case, info in cases.items():
        if (info["raw_bytes"] != info["source"]["expected_bytes"]
                or info["file_count"] != info["source"]["expected_files"]
                or info["path_order_tree_sha256"] != EXPECTED_TREES[case]):
            raise ValueError(f"{case} fixture differs from its known snapshot")
        print(case, info["file_count"], info["raw_bytes"], info["path_order_tree_sha256"])
    with manifest.open("x", encoding="utf-8", newline="\n") as sink:
        json.dump({"mtime_unix_seconds": FIXED_MTIME, "fixtures": cases}, sink,
                  ensure_ascii=False, indent=2)
        sink.write("\n")


if __name__ == "__main__":
    main()

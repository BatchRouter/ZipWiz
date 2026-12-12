"""Fetch and verify the full enwik8 scale control outside the repository."""

import argparse
import hashlib
import io
import json
from pathlib import Path
from urllib.request import urlopen
import zipfile

from fixtures import FIXED_MTIME, describe_case, set_times, write_file


ARCHIVE_NAME = "enwik8.zip"
MEMBER_NAME = "enwik8"
SOURCE = {
    "url": "https://mattmahoney.net/dc/enwik8.zip",
    "source": "https://mattmahoney.net/dc/textdata.html",
    "data_origin": "English Wikipedia contributors, 2006-03-03 snapshot",
    "license": "GNU Free Documentation License (historical Wikipedia text license)",
    "license_url": "https://meta.wikimedia.org/wiki/Licensing_update/Questions_and_Answers",
    "download_bytes": 36_445_475,
    "download_sha256": "547994d9980ebed1288380d652999f38a14fe291a6247c157c3d33d4932534bc",
    "raw_bytes": 100_000_000,
    "raw_sha256": "2b49720ec4d78c3c9fabaee6e4179a5e997302b3a70029f30f2d582218c024a8",
    "published_raw_md5": "a1fa5ffddb56f4953e226637dabbb36a",
    "published_raw_sha1": "57b8363b814821dc9d47aa4d41f58733519076b2",
}


def read_member(local_archive):
    source = local_archive.open("rb") if local_archive else urlopen(SOURCE["url"], timeout=60)
    with source:
        packed = source.read(SOURCE["download_bytes"] + 1)
    if len(packed) != SOURCE["download_bytes"] or hashlib.sha256(packed).hexdigest() != SOURCE["download_sha256"]:
        raise ValueError("the ZIP bytes differ from the pinned enwik8.zip source")
    with zipfile.ZipFile(io.BytesIO(packed)) as archive:
        if archive.namelist() != [MEMBER_NAME] or archive.getinfo(MEMBER_NAME).file_size != SOURCE["raw_bytes"]:
            raise ValueError("enwik8.zip has an unexpected member inventory")
        raw = archive.read(MEMBER_NAME)
    if (
        len(raw) != SOURCE["raw_bytes"]
        or hashlib.sha256(raw).hexdigest() != SOURCE["raw_sha256"]
        or hashlib.md5(raw, usedforsecurity=False).hexdigest() != SOURCE["published_raw_md5"]
        or hashlib.sha1(raw, usedforsecurity=False).hexdigest() != SOURCE["published_raw_sha1"]
    ):
        raise ValueError("the extracted member differs from the published enwik8 input")
    return raw


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path, help="new data directory whose parent already exists")
    parser.add_argument("--manifest", type=Path, help="new JSON manifest outside the data root")
    parser.add_argument("--archive", type=Path, help="reuse a local copy of the exact source ZIP")
    args = parser.parse_args()
    root = args.root.resolve()
    manifest = (args.manifest or root.with_name(root.name + "-manifest.json")).resolve()
    if root.exists() or manifest.exists() or manifest.is_relative_to(root):
        parser.error("data root and manifest must be new paths, with the manifest outside the data root")
    if not root.parent.is_dir() or not manifest.parent.is_dir():
        parser.error("data root and manifest parent directories must already exist")

    payload = read_member(args.archive)
    root.mkdir()
    case_root = root / MEMBER_NAME
    write_file(case_root, MEMBER_NAME, payload)
    del payload
    digest = hashlib.sha256()
    case = describe_case(case_root, [ARCHIVE_NAME], digest)
    inventory = {
        "schema_version": 1,
        "mtime_unix_seconds": FIXED_MTIME,
        "sources": {ARCHIVE_NAME: SOURCE},
        "file_count": case["file_count"],
        "raw_bytes": case["raw_bytes"],
        "path_order_tree_sha256": digest.hexdigest(),
        "cases": [case],
    }
    set_times(root)
    with manifest.open("x", encoding="utf-8", newline="\n") as output:
        json.dump(inventory, output, indent=2, sort_keys=True)
        output.write("\n")
    print(case["name"], case["file_count"], case["raw_bytes"], case["path_order_tree_sha256"])
    print("tree SHA-256", inventory["path_order_tree_sha256"])
    print(f"data directory {root}\nmanifest {manifest}")


if __name__ == "__main__":
    main()

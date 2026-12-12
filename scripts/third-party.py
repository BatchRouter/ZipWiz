"""Collect dependency attribution and the license texts shipped in the locked Rust sources."""

import argparse
from collections import defaultdict
import hashlib
import json
from pathlib import Path
import subprocess


ROOT = Path(__file__).resolve().parents[1]


def license_files(package, folder):
    paths = set()
    declared = package.get("license_file")
    if declared and (folder / declared).is_file():
        paths.add(folder / declared)
    for subfolder in (folder, folder / "licenses", folder / "LICENSES", folder / "fonts"):
        if not subfolder.is_dir():
            continue
        for item in subfolder.iterdir():
            basename = item.name.upper()
            if item.is_file() and (subfolder.name.lower() == "licenses"
                                   or basename.startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "OFL", "COPYRIGHT"))):
                paths.add(item)
    return sorted(paths)


def collect(metadata):
    texts = {}
    source_names = defaultdict(set)
    records = []
    for package in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
        if not package["source"]:
            continue
        folder = Path(package["manifest_path"]).parent
        name = f'{package["name"]} {package["version"]}'
        license_name = package.get("license") or "see included license"
        repository = package.get("repository") or f'https://crates.io/crates/{package["name"]}/{package["version"]}'
        records.append(f"{name} | {license_name} | {repository}")
        for file in license_files(package, folder):
            license_text = file.read_text(encoding="utf-8-sig", errors="replace").strip()
            if license_text:
                digest = hashlib.sha256(license_text.encode()).hexdigest()
                texts[digest] = license_text
                source_names[digest].add(name)
    output = ["ZipWiz dependency notices", "", "Locked build, target and runtime dependencies.", *records, ""]
    for key in sorted(texts):
        output.extend(["Packages: " + ", ".join(sorted(source_names[key])), "", texts[key], ""])
    return "\n".join(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    result = subprocess.run(["cargo", "metadata", "--locked", "--format-version=1"], cwd=ROOT, check=True,
                            stdout=subprocess.PIPE)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(collect(json.loads(result.stdout)), encoding="utf-8", newline="\n")

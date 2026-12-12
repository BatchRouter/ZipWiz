"""Verify the shipped CLI can read every public wire fixture, independent of local encoding."""

import argparse
import hashlib
from pathlib import Path
import subprocess
import tempfile


def files(root):
    return {entry.relative_to(root).as_posix(): entry.read_bytes()
            for entry in root.rglob("*") if entry.is_file()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", required=True, type=Path)
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    fixtures = Path(__file__).resolve().parents[1] / "fixtures"
    expected = {"sample/" + key: contents for key, contents in files(fixtures / "sample").items()}
    # Git's text checkout settings can change line endings in the working tree.
    expected = {key: data.replace(b"\r\n", b"\n") for key, data in expected.items()}
    sums = {}
    for line in (fixtures / "SHA256SUMS").read_text(encoding="utf-8").splitlines():
        digest, name = line.split()
        sums[name] = digest
    names = {preset + ".zwz" for preset in ("quick", "standard", "maximum")}
    if set(sums) != names:
        raise ValueError("the public manifest must contain exactly the three preset fixtures")
    with tempfile.TemporaryDirectory(prefix="zipwiz-reader-") as work:
        for name in sorted(names):
            archive = fixtures / name
            if hashlib.sha256(archive.read_bytes()).hexdigest() != sums[name]:
                raise ValueError(f"fixture digest mismatch for {name}")
            output = Path(work) / archive.stem
            subprocess.run([cli, "test", archive], check=True)
            subprocess.run([cli, "extract", archive, output], check=True)
            if files(output) != expected:
                raise ValueError(f"restored filenames or bytes differ for {name}")
    print("All three reference archives restored the original names and bytes.")


if __name__ == "__main__":
    main()

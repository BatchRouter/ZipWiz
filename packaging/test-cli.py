"""Check a shipped ZipWiz CLI and optional bundled 7-Zip backend."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile


cli = Path(sys.argv[1]).resolve(strict=True)
version = sys.argv[2]
backend = Path(sys.argv[3]).resolve(strict=True) if len(sys.argv) > 3 else None
assert subprocess.check_output([cli, "--version"], encoding="utf-8").strip() == f"zipwiz {version}"

with tempfile.TemporaryDirectory(prefix="zipwiz-package-") as directory:
    work = Path(directory)
    name = "référence files.txt"
    data = b"ZipWiz packaged executable smoke test\n" * 256
    (work / name).write_bytes(data)

    def invoke(*args):
        return subprocess.check_output([cli, *args], cwd=work, encoding="utf-8")

    for suffix in ("zwz", "zip"):
        archive = f"fixture.{suffix}"
        extra = ("--format", "zip") if suffix == "zip" else ()
        invoke("create", archive, name, *extra)
        listing = json.loads(invoke("list", archive, "--json"))
        assert len(listing) == 1 and listing[0]["name"] == name, listing
        invoke("test", archive)
        output = work / f"restore-{suffix}"
        invoke("extract", archive, output)
        assert sorted(path.name for path in output.iterdir()) == [name]
        assert (output / name).read_bytes() == data

    if backend:
        formats = subprocess.check_output([backend, "i"], cwd=work, encoding="utf-8")
        assert "Rar5" in formats, formats
        subprocess.run([backend, "a", "-t7z", "fixture.7z", name], cwd=work, check=True,
                       stdout=subprocess.DEVNULL)
        output = work / "restore-7z"
        invoke("extract", "fixture.7z", output)
        assert (output / name).read_bytes() == data

print(f"{cli.name} {version} restored native and ZIP archives byte for byte.")

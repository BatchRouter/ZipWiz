"""Check a shipped ZipWiz CLI and optional bundled 7-Zip backend."""

import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile


cli = Path(sys.argv[1]).resolve(strict=True)
version = sys.argv[2]
backend = Path(sys.argv[3]).resolve(strict=True) if len(sys.argv) > 3 else None
assert cli.name in {"zwz", "zwz.exe"}, cli.name
assert subprocess.check_output([cli, "--version"], encoding="utf-8").strip() == f"zwz {version}"


def write_cabinet(path, contents):
    # MS-CAB with one uncompressed folder, file, and data block.
    file_record = struct.pack("<IIHHHH", len(contents), 0, 0, 0x5021, 0, 0x20) + b"cab fixture.txt\0"
    files_offset = 36 + 8
    data_offset = files_offset + len(file_record)
    header = struct.pack("<4s5IBB5H", b"MSCF", 0, data_offset + 8 + len(contents), 0, files_offset, 0,
                         3, 1, 1, 1, 0, 0, 0)
    folder = struct.pack("<IHH", data_offset, 1, 0)
    data_block = struct.pack("<IHH", 0, len(contents), len(contents)) + contents
    path.write_bytes(header + folder + file_record + data_block)


with tempfile.TemporaryDirectory(prefix="zipwiz-package-") as directory:
    work = Path(directory).resolve(strict=True)
    name = "référence files.txt"
    data = b"ZipWiz packaged executable smoke test\n" * 256
    (work / name).write_bytes(data)

    def invoke(*args, env=None):
        return subprocess.check_output([cli, *args], cwd=work, encoding="utf-8", env=env)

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
        cabinet = work / "fixture.cab"
        write_cabinet(cabinet, data)
        output = work / "restore-cab"
        # An unpacked system package can be staged under an arbitrary prefix.
        environment = dict(os.environ, ZIPWIZ_7Z=str(backend))
        invoke("extract", cabinet, output, env=environment)
        assert (output / "cab fixture.txt").read_bytes() == data

        # Vendor formats restore every member from one 7-Zip stream split by the listed sizes.
        # Mix empty, small and large members across folders, then restore all and a selection.
        tree = work / "wim-tree"
        members = {
            "a.txt": b"first member\n",
            "empty.txt": b"",
            "dir/b.bin": bytes(i * 7 % 251 for i in range(300_000)),
            "dir/sub/c.txt": b"nested member\n" * 50,
        }
        for member, contents in members.items():
            (tree / member).parent.mkdir(parents=True, exist_ok=True)
            (tree / member).write_bytes(contents)
        subprocess.run([backend, "a", "-twim", "-r", str(work / "fixture.wim"), "*"], cwd=tree,
                       check=True, stdout=subprocess.DEVNULL)
        output = work / "restore-wim"
        invoke("extract", "fixture.wim", output, env=environment)
        for member, contents in members.items():
            assert (output / member).read_bytes() == contents, member
        output = work / "restore-wim-selected"
        invoke("extract", "fixture.wim", output, "--member", "dir/sub", "--member", "empty.txt",
               env=environment)
        assert sorted(p.relative_to(output).as_posix() for p in output.rglob("*") if p.is_file()) \
            == ["dir/sub/c.txt", "empty.txt"]
        assert (output / "dir/sub/c.txt").read_bytes() == members["dir/sub/c.txt"]

extensions = "native, ZIP, 7z, CAB, and WIM" if backend else "native and ZIP"
print(f"{cli.name} {version} restored {extensions} archives byte for byte.")

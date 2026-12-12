"""Stage an exact upstream 7-Zip reader, notices and matching source for a full ZipWiz package."""

import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import urllib.request


BASE = "https://github.com/ip7z/7zip/releases/download/26.06/"
FILES = {
    "windows-x64": ("7z2606-x64.exe", "9b697f65ecc2d9b0152f5ee96d72dde522a7827690349d9307935dacf40f42ec"),
    "windows-arm64": ("7z2606-arm64.exe", "036a00d478ef81f4b4b85fb37b0f934d558341f3f51aa7d36d2a26454740e625"),
    "linux-x64": ("7z2606-linux-x64.tar.xz", "2b539cf067b2ad48e1baa5093dbaa8818b73542d1222a0ffde9dc5f2922ea62e"),
    "linux-arm64": ("7z2606-linux-arm64.tar.xz", "edcc408aacce77da5223728f2eceb5e9f6dc713b8a9df934ad21e2a7f7560627"),
    "macos-intel": ("7z2606-mac-x64.tar.xz", "3af68b124052da7fc2a246c96b0bea6a68bfee389baa788f4cead1a133445586"),
    "macos-apple-silicon": ("7z2606-mac.tar.xz", "b6f17920b4240940461dac8ef4009891881ac44d2a5ead625ede2ec8472185dd"),
    "source": ("7z2606-src.tar.xz", "a4e374c8f864f51df48c2cfd0e1413ec3b2ea030deae852d6a655402ebb61ac4"),
}

WINDOWS_MEMBERS = {
    "windows-x64": {
        "7z.exe": "dc0493429fe28136fcb177a0e77c9875cbb3b0bff5f2f8eeba4df302e98cef76",
        "7z.dll": "500db9eb17f3c21b729ba41dd02ecfe1823da05028c7e4ba129084cc74cc364e",
    },
    "windows-arm64": {
        "7z.exe": "07cf11646461bcd50b81ed015db18af55d9f434126a08f30b8d92c3efaaa744e",
        "7z.dll": "61812c2d4ab562c23d1ab0f39d8e591fe5bbf3bf80318652f5bc3e4e9e0c6611",
    },
}


def fetch(key, cache):
    name, expected = FILES[key]
    target = cache / name
    if not target.is_file():
        with tempfile.NamedTemporaryFile(dir=cache, delete=False) as handle:
            loading = Path(handle.name)
        try:
            with urllib.request.urlopen(BASE + name, timeout=90) as response, loading.open("wb") as out:
                shutil.copyfileobj(response, out)
            if hashlib.sha256(loading.read_bytes()).hexdigest() != expected:
                raise ValueError(f"7-Zip release SHA-256 mismatch for {name}")
            os.replace(loading, target)
        finally:
            loading.unlink(missing_ok=True)
    if hashlib.sha256(target.read_bytes()).hexdigest() != expected:
        raise ValueError(f"cached 7-Zip SHA-256 mismatch for {name}")
    return target


def copy_member(archive, member, output):
    info = archive.getmember(member)
    if not info.isfile():
        raise ValueError(f"expected regular file {member}")
    with archive.extractfile(info) as source, output.open("xb") as target:
        shutil.copyfileobj(source, target)


def windows_extractor(explicit):
    if explicit is not None:
        return explicit.resolve(strict=True)
    for variable in ("ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"):
        if root := os.environ.get(variable):
            executable = Path(root) / "7-Zip" / "7z.exe"
            if executable.is_file():
                return executable
    raise ValueError("Install 7-Zip on the build host or pass --extractor pointing to its CLI.")


def stage(platform, out, cache, extractor=None):
    cache.mkdir(parents=True, exist_ok=True)
    package = fetch(platform, cache)
    source = fetch("source", cache)
    out.mkdir(parents=True, exist_ok=True)
    if any(out.iterdir()):
        raise ValueError(f"staging destination must be empty: {out}")
    if platform.startswith("windows-"):
        # An installed reader extracts selected members of the upstream SFX as data.
        members = WINDOWS_MEMBERS[platform]
        subprocess.run([windows_extractor(extractor), "x", "-y", f"-o{out.resolve()}",
                        package.resolve(), *members, "License.txt"], check=True)
        for name, digest in members.items():
            if hashlib.sha256((out / name).read_bytes()).hexdigest() != digest:
                raise ValueError(f"Upstream {platform} member SHA-256 mismatch for {name}")
        if not (out / "License.txt").is_file():
            raise ValueError("7-Zip distribution is missing its license")
    else:
        with tarfile.open(package, "r:xz") as archive:
            for name in ("7zz", "License.txt"):
                copy_member(archive, name, out / name)
        (out / "7zz").chmod(0o755)
    with tarfile.open(source, "r:xz") as archive:
        for name in ("copying.txt", "unRarLicense.txt"):
            copy_member(archive, "DOC/" + name, out / name)
    shutil.copyfile(source, out / source.name)
    (out / "SOURCE.txt").write_text(
        "7-Zip 26.06 by Igor Pavlov. The upstream executable is unmodified.\n"
        "The full corresponding source is included beside this file.\n"
        + BASE + source.name + "\nBinary distribution: " + BASE + package.name + "\n",
        encoding="utf-8",
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--platform", required=True, choices=[k for k in FILES if k != "source"])
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--cache", type=Path, default=Path(tempfile.gettempdir()) / "zipwiz-7zip-26.06")
    parser.add_argument("--extractor", type=Path, help="Installed 7-Zip CLI for staging Windows backend files")
    args = parser.parse_args()
    stage(args.platform, args.out, args.cache, args.extractor)

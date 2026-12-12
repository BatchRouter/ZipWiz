"""Check release-candidate edits, member metadata, and independent archive readers."""

import argparse
import gzip
import hashlib
import os
from pathlib import Path
import stat
import subprocess
import tarfile
import tempfile
import zipfile


FIXTURE_TIME_NS = 1_577_836_800_123_456_700


def execute(executable, work, *args, status=0):
    command = [executable, *args]
    run = subprocess.run(command, cwd=work, capture_output=True, timeout=120)
    if run.returncode != status:
        detail = (run.stdout + run.stderr).decode("utf-8", errors="replace")
        raise AssertionError(f"{executable.name} {args!r}: status {run.returncode}, expected {status}\n{detail}")


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def files(root):
    return {path.relative_to(root).as_posix(): path.read_bytes()
            for path in root.rglob("*") if path.is_file()}


def same_metadata(source, restored, *, check_mode):
    expected = source.stat()
    observed = restored.stat()
    assert observed.st_mtime_ns == expected.st_mtime_ns, (restored, observed.st_mtime_ns, expected.st_mtime_ns)
    if check_mode:
        assert stat.S_IMODE(observed.st_mode) == stat.S_IMODE(expected.st_mode), restored


def make_fixture(work):
    source = work / "reports"
    nested = source / "original"
    nested.mkdir(parents=True)
    (source / "empty").mkdir()
    (source / "untouched.txt").write_bytes(b"untouched member\n")
    (nested / "caf\u00e9.txt").write_bytes(b"ordinary UTF-8 member name\n")
    (nested / "second.bin").write_bytes(bytes(range(256)) * 129)
    if os.name == "posix":
        (nested / "caf\u00e9.txt").chmod(0o751)
        nested.chmod(0o711)
    for path in [*source.rglob("*"), source]:
        os.utime(path, ns=(FIXTURE_TIME_NS, FIXTURE_TIME_NS))
    return source


def check_native(cli, work, source):
    archive = work / "reports.zwz"
    execute(cli, work, "create", archive, source)
    execute(cli, work, "test", archive)
    before = digest(archive)
    execute(cli, work, "rename", archive, "reports/original", "reports/empty", status=1)
    assert digest(archive) == before, "a rejected rename changed the archive"

    execute(cli, work, "rename", archive, "reports/original", "reports/new-name")
    replacement = work / "replacement.txt"
    replacement.write_bytes(b"replacement member contents\n")
    execute(cli, work, "replace-member", archive, "reports/untouched.txt", replacement)
    execute(cli, work, "test", archive)
    restored = work / "native-restored"
    execute(cli, work, "extract", archive, restored, "--member", "reports/new-name")
    assert files(restored) == {"reports/new-name/" + key: contents
                               for key, contents in files(source / "original").items()}
    assert not (restored / "reports" / "empty").exists()
    for part in ("", "caf\u00e9.txt", "second.bin"):
        same_metadata(source / "original" / part, restored / "reports" / "new-name" / part,
                      check_mode=os.name == "posix")
    replaced = work / "native-replaced"
    execute(cli, work, "extract", archive, replaced, "--member", "reports/untouched.txt")
    replaced_file = replaced / "reports/untouched.txt"
    assert replaced_file.read_bytes() == replacement.read_bytes()
    same_metadata(source / "untouched.txt", replaced_file, check_mode=os.name == "posix")

    merged = work / "merged"
    existing = merged / "reports" / "new-name"
    existing.mkdir(parents=True)
    (existing / "keep.txt").write_bytes(b"existing directory member\n")
    local_time = FIXTURE_TIME_NS + 80_000_000_000
    os.utime(existing, ns=(local_time, local_time))
    existing_time = existing.stat().st_mtime_ns
    execute(cli, work, "extract", archive, merged, "--member", "reports/new-name/second.bin")
    assert files(merged) == {"reports/new-name/keep.txt": b"existing directory member\n",
                             "reports/new-name/second.bin": (source / "original/second.bin").read_bytes()}
    assert existing.stat().st_mtime_ns == existing_time, "extract changed the existing directory's mtime"

    conflict = work / "conflict"
    (conflict / "reports").mkdir(parents=True)
    (conflict / "reports" / "untouched.txt").write_bytes(b"existing destination\n")
    expected = files(conflict)
    execute(cli, work, "extract", archive, conflict, status=1)
    assert files(conflict) == expected
    assert sorted(p.relative_to(conflict).as_posix() for p in conflict.iterdir()) == ["reports"]
    assert sorted(p.name for p in (conflict / "reports").iterdir()) == ["untouched.txt"]
    print("Native rename, replacement, selective metadata restore and overwrite rollback passed.")


def snapshot_archive(path, cls):
    if cls == "zip":
        with zipfile.ZipFile(path) as archive:
            assert archive.testzip() is None
            return {entry.filename: (entry.is_dir(), archive.read(entry), entry.date_time, entry.external_attr)
                    for entry in archive.infolist()}
    with tarfile.open(path, "r:*") as archive:
        return {entry.name: (entry.isdir(), b"" if entry.isdir() else archive.extractfile(entry).read(),
                             entry.mtime, entry.mode)
                for entry in archive.getmembers()}


def check_foreign(cli, work, source, cls):
    archive = work / f"interchange.{cls}"
    execute(cli, work, "create", archive, source)
    before = snapshot_archive(archive, cls)
    original = "reports/original/second.bin"
    renamed = "reports/original/moved.bin"
    assert before[original][1] == (source / "original" / "second.bin").read_bytes()
    marker = digest(archive)
    execute(cli, work, "rename", archive, original, "reports/untouched.txt", status=1)
    assert digest(archive) == marker, f"rejected {cls} rewrite changed bytes"

    execute(cli, work, "rename", archive, original, renamed)
    execute(cli, work, "test", archive)
    expected = before.copy()
    expected[renamed] = expected.pop(original)
    assert snapshot_archive(archive, cls) == expected, f"{cls} reader observed metadata or content changes"
    destination = work / f"{cls}-selected"
    execute(cli, work, "extract", archive, destination, "--member", renamed)
    assert files(destination) == {renamed: before[original][1]}

    unrepresentable = work / f"with-wrapper-metadata.{cls}"
    if cls == "zip":
        unrepresentable.write_bytes(archive.read_bytes())
        with zipfile.ZipFile(unrepresentable, "a") as writer:
            writer.comment = b"Original ZIP comment must survive or block editing."
    else:
        with unrepresentable.open("wb") as stream:
            with gzip.GzipFile(filename="original.tar", mode="wb", fileobj=stream, mtime=1577836800) as writer:
                writer.write(gzip.decompress(archive.read_bytes()))
    marker = digest(unrepresentable)
    execute(cli, work, "rename", unrepresentable, renamed, original, status=1)
    assert digest(unrepresentable) == marker, f"rejected {cls} wrapper rewrite changed bytes"
    print(f"Independent {cls} reader verified rename, timestamps, untouched members and selected restore.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", required=True, type=Path, help="release-candidate ZipWiz executable")
    args = parser.parse_args()
    cli = args.cli.resolve(strict=True)
    parent = Path(tempfile.gettempdir()).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="zipwiz-workflows-", dir=parent) as directory:
        work = Path(directory).resolve(strict=True)
        assert work.parent == parent
        source = make_fixture(work)
        check_native(cli, work, source)
        for format_name in ("zip", "tar.gz"):
            check_foreign(cli, work, source, format_name)


if __name__ == "__main__":
    main()


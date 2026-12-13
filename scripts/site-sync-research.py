"""Import the public, offline ZipWiz research snapshot from its owning repository."""
from __future__ import annotations

import argparse
from hashlib import sha256
from html import escape
from io import BytesIO
import json
from pathlib import Path, PurePosixPath
import posixpath
import re
import subprocess
import tarfile
from urllib.parse import quote, urlsplit

from site_research_views import LAB_VIEWS, render_lab_view, snapshot_path

SOURCE_REV = "43f0ecd1dc7f4f589213ad23d0bfe585875acf11"
SOURCE_ROOT = PurePosixPath("research/zipwiz")
SOURCE_BROWSER = f"https://github.com/BatchRouter/CoreWiz/blob/{SOURCE_REV}/"
TEXT_EXTENSIONS = {".csv", ".html", ".json", ".lock", ".md", ".py", ".rs", ".toml", ".txt"}
PRIVATE_MARKERS = re.compile(
    r"(?i)(?:[A-Z]:[\\/]+Users[\\/]+(?!<|example)|/mnt/[a-z]/Users/|"
    r"\.codex[\\/]+worktrees|/home/(?!runner\b|user\b|example\b)[A-Za-z0-9._-]+/|"
    r"(?<!\d)192\.168\.\d{1,3}\.\d{1,3}(?![\d.]))"
)
MARKDOWN_LINK = re.compile(r"(?P<open>!?\[[^\]\n]*\]\()(?P<value>[^)\s]+)(?=\))")
HTML_LINK = re.compile(r'(?P<open>(?:href|src)=")(?P<value>[^"]+)(?=")')


FRONTEND_WORKSPACE = re.compile(r"/tmp/zipwiz-frontend-[a-zA-Z0-9_-]+")


def source_link(value: str, member: PurePosixPath) -> str:
    split = urlsplit(value)
    if split.scheme or split.netloc or not split.path or split.path.startswith("/"):
        return value
    repo_path = PurePosixPath(posixpath.normpath(posixpath.join(str(member.parent), split.path)))
    if repo_path.is_relative_to(SOURCE_ROOT):
        return value
    fragment = f"#{split.fragment}" if split.fragment else ""
    return f"{SOURCE_BROWSER}{quote(str(repo_path), safe='/')}{fragment}"


def imported(entries, source_file: PurePosixPath, export: Path, keep: dict[str, str]) -> None:
    relative = source_file.relative_to(SOURCE_ROOT)
    extension = relative.suffix.lower()
    if not extension or relative.name.endswith(".template.html"):
        return
    content = entries[source_file]
    if extension in TEXT_EXTENSIONS:
        original = content.decode("utf-8-sig").replace("\r\n", "\n")
        if PRIVATE_MARKERS.search(original):
            raise ValueError(f"Local-only path or network address in {source_file}")
        text = FRONTEND_WORKSPACE.sub("$WORKSPACE", original)
        if extension in {".html", ".md"}:
            matcher = HTML_LINK if extension == ".html" else MARKDOWN_LINK
            text = matcher.sub(
                lambda match: match["open"] + source_link(match["value"], source_file),
                text,
            )
        if relative.name in LAB_VIEWS:
            text = label_benchmark(text)
        content = text.encode("utf-8")
    target = export.joinpath(*relative.parts)
    target.parent.mkdir(parents=True, exist_ok=True)
    if relative.as_posix() in {f"combinations/{name}" for name in LAB_VIEWS}:
        receipt = export / snapshot_path(relative.name)
        receipt.parent.mkdir(parents=True, exist_ok=True)
        receipt.write_bytes(content)
        branded_view = render_lab_view(relative.name, content.decode("utf-8"), target)
        target.write_text(branded_view, encoding="utf-8", newline="\n")
    else:
        target.write_bytes(content)
    keep[relative.as_posix()] = sha256(content).hexdigest()


def label_benchmark(text: str) -> str:
    css = '<link rel="stylesheet" href="../../../assets/research-lab.css">'
    if "</head>" not in text:
        raise ValueError("Expected a head element in research HTML")
    text = text.replace("</head>", css + "</head>", 1)
    bar = (
        '<aside aria-label="Research snapshot" class="zipwiz-research-banner">'
        'CoreWiz research snapshot · Experimental lab and measured stock tools · '
        '<a href="../../">Research overview</a></aside>'
    )
    text, changed = re.subn(r"(<body(?:\s[^>]*)?>)", r"\1" + bar, text, count=1)
    if changed != 1:
        raise ValueError("Expected a body element in research HTML")
    return text


def load_entries(repository: Path) -> dict[PurePosixPath, bytes]:
    command = ["git", "-C", str(repository), "archive", "--format=tar", SOURCE_REV, str(SOURCE_ROOT)]
    payload = subprocess.check_output(command)
    with tarfile.open(fileobj=BytesIO(payload), mode="r:") as archive:
        entries = {}
        for record in archive:
            if not record.isfile():
                continue
            member = PurePosixPath(record.name)
            if member.is_absolute() or ".." in member.parts or not member.is_relative_to(SOURCE_ROOT):
                raise ValueError(f"Unexpected source archive path: {record.name}")
            with archive.extractfile(record) as content:
                entries[member] = content.read()
        return entries


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corewiz", type=Path, help="Local CoreWiz checkout containing the pinned revision")
    args = parser.parse_args()
    export = Path(__file__).resolve().parents[1] / "site" / "research" / "lab"
    entries = load_entries(args.corewiz)
    manifest = {}
    for member in sorted(entries):
        imported(entries, member, export, manifest)
    for page in LAB_VIEWS:
        if f"combinations/{page}" not in manifest:
            raise ValueError(f"Missing research page: {page}")
    provenance = {
        "repository": "https://github.com/BatchRouter/CoreWiz",
        "commit": SOURCE_REV,
        "tree": str(SOURCE_ROOT),
        "context": "Experimental lab and stock benchmarks. Read the separate ZipWiz release measurements for the shipped binary.",
        "transformations": [
            "Added the ZipWiz research banner and suite fonts to the five rendered pages.",
            "Repointed links leaving the mirrored research tree to the pinned source repository.",
            "Normalized disposable frontend fixture workspace prefixes in the affected raw receipts.",
            "Stored text as UTF-8 with LF line endings on every host.",
            "Omitted HTML templates and dotfiles.",
        ],
        "publishedSha256": manifest,
    }
    (export / "SNAPSHOT.json").write_text(
        json.dumps(provenance, indent=2) + "\n", encoding="utf-8", newline="\n",
    )
    print(f"Imported {len(manifest)} research files at {SOURCE_REV}")


if __name__ == "__main__":
    main()


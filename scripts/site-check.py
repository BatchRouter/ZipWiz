"""Verify the ZipWiz Pages site and the pinned offline research snapshot."""
from __future__ import annotations

import argparse
from hashlib import sha256
from html.parser import HTMLParser
import json
from pathlib import Path
import re
from urllib.parse import unquote, urlsplit
from urllib.request import Request, urlopen

TAG = "v0.1.0"
RELEASE = "https://github.com/BatchRouter/ZipWiz"
ASSETS = {
    "zipwiz-windows-x64-setup.exe",
    "zipwiz-windows-x64-portable.zip",
    "zipwiz-windows-x64-cli.zip",
    "zipwiz-windows-arm64-setup.exe",
    "zipwiz-windows-arm64-portable.zip",
    "zipwiz-windows-arm64-cli.zip",
    "zipwiz-linux-x64.deb",
    "zipwiz-linux-x64.rpm",
    "zipwiz-linux-x64.tar.gz",
    "zipwiz-linux-x64-cli.tar.gz",
    "zipwiz-linux-arm64.deb",
    "zipwiz-linux-arm64.rpm",
    "zipwiz-linux-arm64.tar.gz",
    "zipwiz-linux-arm64-cli.tar.gz",
    "zipwiz-macos-intel.dmg",
    "zipwiz-macos-intel.tar.gz",
    "zipwiz-macos-intel-cli.tar.gz",
    "zipwiz-macos-apple-silicon.dmg",
    "zipwiz-macos-apple-silicon.tar.gz",
    "zipwiz-macos-apple-silicon-cli.tar.gz",
    "zipwiz-macos-universal.dmg",
    "install.sh",
    "SHA256SUMS",
}
MARKDOWN_LINKS = re.compile(r"!?\[[^\]\n]*\]\(([^)\s]+)\)")
SCRIPT_DATA = re.compile(
    r'<script type="application/json" id="scorecard-data">(.+?)</script>', re.S,
)


class Page(HTMLParser):
    def __init__(self, path: Path):
        super().__init__(convert_charrefs=True)
        self.links = []
        self.ids = set()
        self.canonicals = []
        self.content = path.read_text(encoding="utf-8-sig")
        self.feed(self.content)

    def handle_starttag(self, tag, raw):
        attributes = dict(raw)
        for key in ("href", "src"):
            if attributes.get(key):
                self.links.append(attributes[key])
        if "id" in attributes:
            self.ids.add(attributes["id"])
        if tag == "link" and attributes.get("rel") == "canonical":
            self.canonicals.append(attributes["href"])
        if tag in {"source", "img"} and attributes.get("srcset"):
            self.links += [
                item.strip().split()[0] for item in attributes["srcset"].split(",") if item.strip()
            ]


def asset_names(home: Page) -> set[str]:
    prefix = f"{RELEASE}/releases/download/{TAG}/"
    downloads = [link for link in home.links if "/releases/download/" in link]
    if any(not link.startswith(prefix) for link in downloads):
        raise ValueError(f"Every product download must pin {TAG}")
    return {link.removeprefix(prefix) for link in downloads}


def check_release(expected):
    path = f"https://api.github.com/repos/BatchRouter/ZipWiz/releases/tags/{TAG}"
    headers = {"User-Agent": "ZipWiz Pages verification"}
    with urlopen(Request(path, headers=headers), timeout=30) as response:
        release = json.load(response)
    if release["draft"] or release["prerelease"]:
        raise ValueError("The website must link a public stable release")
    assets = {asset["name"]: asset for asset in release["assets"]}
    if expected != set(assets):
        raise ValueError(f"Missing release assets {sorted(expected - set(assets))}; "
                         f"unlisted assets {sorted(set(assets) - expected)}")
    manifest = assets["SHA256SUMS"]["browser_download_url"]
    with urlopen(Request(manifest, headers=headers), timeout=30) as response:
        published = {
            match[1] for line in response.read().decode("utf-8-sig").splitlines()
            if (match := re.fullmatch(r"[a-fA-F0-9]{64} [ *](.+)", line))
        }
    if published != expected - {"SHA256SUMS"}:
        raise ValueError("Published checksum manifest does not cover the download options")
    for item in assets.values():
        with urlopen(Request(item["browser_download_url"], headers=headers, method="HEAD"), timeout=30) as response:
            if response.status != 200:
                raise ValueError(f"Public release link returned HTTP {response.status}: {item['name']}")
    print(f"PASS {len(assets)} public release links and SHA-256 manifest coverage")


def check_local(root: Path):
    pages = {path: Page(path) for path in root.rglob("*.html")}
    failures = []
    destinations = set()
    for path in sorted(root.rglob("*")):
        if path in pages:
            page = pages[path]
            links = page.links[:]
            if (data := SCRIPT_DATA.search(page.content)):
                receipts = json.loads(data[1])
                links += [row["source"] for row in receipts["rows"]]
                links += [issue["source"] for lane in receipts["lanes"].values()
                          for issue in lane.get("issues", []) if issue.get("source")]
        elif path.suffix == ".md":
            links = MARKDOWN_LINKS.findall(path.read_text(encoding="utf-8-sig"))
        else:
            continue
        for link in set(links):
            split = urlsplit(link)
            if split.scheme or split.netloc:
                continue
            if split.path.startswith("/ZipWiz/"):
                target = (root / unquote(split.path.removeprefix("/ZipWiz/"))).resolve()
            elif split.path:
                target = (path.parent / unquote(split.path)).resolve()
            else:
                target = path
            if target.is_dir():
                target /= "index.html"
            if not target.is_relative_to(root) or not target.is_file():
                failures.append(f"{path.relative_to(root)}: {link}")
                continue
            destinations.add(target)
            fragment = unquote(split.fragment)
            if fragment and target in pages and "=" not in fragment and fragment not in pages[target].ids:
                nav = {"top5", "programs", "all-size", "recipes", "external"}
                if target.name != "benchmarks.html" or fragment not in nav:
                    failures.append(f"{path.relative_to(root)}: unknown anchor {link}")
    if failures:
        raise ValueError("Unresolved site links:\n" + "\n".join(failures))
    print(f"PASS {len(destinations)} local destinations and HTML anchors")
    return pages


def check_snapshot(root: Path):
    snapshot = root / "research" / "lab"
    details = json.loads((snapshot / "SNAPSHOT.json").read_text(encoding="utf-8"))
    listed = details["publishedSha256"]
    present = {path.relative_to(snapshot).as_posix() for path in snapshot.rglob("*")
               if path.is_file() and path.name != "SNAPSHOT.json"}
    if present != listed.keys():
        raise ValueError(f"Unmanifested or missing mirror files: {sorted(present ^ listed.keys())}")
    for path, digest in listed.items():
        if sha256((snapshot / path).read_bytes()).hexdigest() != digest:
            raise ValueError(f"Research mirror checksum differs for {path}")
    print(f"PASS {len(listed)} research snapshot hashes")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--published", action="store_true", help="Also verify public release asset endpoints")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1] / "site"
    pages = check_local(root)
    home = pages[root / "index.html"]
    research = pages[root / "research" / "index.html"]
    if home.canonicals != ["https://batchrouter.github.io/ZipWiz/"]:
        raise ValueError("Unexpected product canonical URL")
    if research.canonicals != ["https://batchrouter.github.io/ZipWiz/research/"]:
        raise ValueError("Unexpected research canonical URL")
    for page in [home, research]:
        if "https://batchrouter.com" not in page.links:
            raise ValueError("Missing linked BatchRouter attribution")
    expected = asset_names(home)
    if expected != ASSETS:
        raise ValueError(f"Download link contract differs: {sorted(expected ^ ASSETS)}")
    print(f"PASS {len(expected)} pinned download links, canonical URLs and attribution")
    check_snapshot(root)
    if args.published:
        check_release(expected)


if __name__ == "__main__":
    main()


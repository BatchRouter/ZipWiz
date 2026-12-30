"""Verify the ZipWiz Pages site and the pinned offline research snapshot."""
from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from html import escape
from html.parser import HTMLParser
import json
from os import environ
from pathlib import Path
import re
from shlex import quote
import tomllib
from urllib.error import HTTPError
from urllib.parse import unquote, urljoin, urlsplit
from urllib.request import Request, urlopen

from site_research_views import LAB_VIEWS, render_lab_view, snapshot_path

TAG = "v0.3.15"
RELEASE = "https://github.com/BatchRouter/ZipWiz"
API = f"https://api.github.com/repos/BatchRouter/ZipWiz/releases/tags/{TAG}"
HEADERS = {"User-Agent": "ZipWiz Pages verification", "Accept-Encoding": "identity"}
SOURCE_REV = "e29a2ec92821ac523dd16cd2c97cc709d2da6c87"
RAW_SOURCE = "https://raw.githubusercontent.com/BatchRouter/ZipWiz"
SCOOP_MANIFEST = "https://raw.githubusercontent.com/BatchRouter/StartWiz/main/bucket/zipwiz.json"
PAGES_INSTALLER = "https://batchrouter.github.io/ZipWiz/install.sh"
CURL_INSTALL = "curl -q -fsSL --proto '=https' --proto-redir '=https'"
ASSETS = {
    "zipwiz-windows-x64-setup.exe",
    "zipwiz-windows-x64-portable.zip",
    "zipwiz-windows-x64-cli.zip",
    "zipwiz-windows-arm64-setup.exe",
    "zipwiz-windows-arm64-portable.zip",
    "zipwiz-windows-arm64-cli.zip",
    "zipwiz-linux-x64.AppImage",
    "zipwiz-linux-x64.deb",
    "zipwiz-linux-x64.rpm",
    "zipwiz-linux-x64.tar.gz",
    "zipwiz-linux-x64-cli.tar.gz",
    "zipwiz-linux-arm64.AppImage",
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
    "zipwiz-macos-universal.pkg",
    "ZipWiz-Setup.ewz",
    "install.sh",
    "install.ps1",
    "SHA256SUMS",
}
# AppImage update tools read these. The page does not list them, because nobody opens one.
UPDATE_FILES = {"zipwiz-linux-x64.AppImage.zsync", "zipwiz-linux-arm64.AppImage.zsync"}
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
        self.icons = []
        self.structured_data = []
        self.in_json_ld = False
        self.heading = ""
        self.in_heading = False
        self.content = path.read_text(encoding="utf-8-sig")
        self.feed(self.content)
        self.close()

    def handle_starttag(self, tag, raw):
        attributes = dict(raw)
        for key in ("href", "src"):
            if attributes.get(key):
                self.links.append(attributes[key])
        if "id" in attributes:
            self.ids.add(attributes["id"])
        if tag == "link" and attributes.get("rel") == "canonical":
            self.canonicals.append(attributes["href"])
        if tag == "link" and attributes.get("rel") == "icon":
            self.icons.append(attributes["href"])
        if tag == "script" and attributes.get("type") == "application/ld+json":
            self.in_json_ld = True
        if tag == "h1":
            self.in_heading = True
        if tag in {"source", "img"} and attributes.get("srcset"):
            self.links += [
                item.strip().split()[0] for item in attributes["srcset"].split(",") if item.strip()
            ]

    def handle_data(self, data):
        if self.in_json_ld:
            self.structured_data.append(json.loads(data))
        if self.in_heading:
            self.heading += data

    def handle_endtag(self, tag):
        if tag == "script":
            self.in_json_ld = False
        if tag == "h1":
            self.in_heading = False


def check_metadata(root: Path, pages: dict[Path, Page]):
    home = pages[root / "index.html"]
    base = home.canonicals[0]
    for path, page in pages.items():
        source = base + path.relative_to(root).as_posix()
        if not any(urljoin(source, icon) == base + "assets/zipwiz.svg" for icon in page.icons):
            raise ValueError(f"{path.relative_to(root)}: missing ZipWiz favicon")

    guide = pages[root / "restore-one-file/index.html"]
    url = base + "restore-one-file/"
    if not any(urljoin(base, link) == url for link in home.links) or guide.canonicals != [url]:
        raise ValueError("Check the homepage link and canonical URL for the restore guide")
    records = {item["@type"]: item for item in guide.structured_data if item.get("@context") == "https://schema.org"}
    if not {"TechArticle", "BreadcrumbList"} <= records.keys():
        raise ValueError("Restore guide must include TechArticle and BreadcrumbList structured data")
    article = records["TechArticle"]
    if article["headline"] != guide.heading.strip() or article["url"] != url or article["mainEntityOfPage"] != url:
        raise ValueError("Restore guide article must match the heading and canonical URL")
    crumbs = [(item["position"], item["name"], item["item"]) for item in records["BreadcrumbList"]["itemListElement"]]
    if crumbs != [(1, "ZipWiz", base), (2, guide.heading.strip(), url)]:
        raise ValueError("Restore guide breadcrumbs must lead from ZipWiz to the guide")
    print(f"PASS {len(pages)} ZipWiz favicons and restore guide article, breadcrumbs and homepage link")


def asset_names(home: Page) -> set[str]:
    prefix = f"{RELEASE}/releases/download/{TAG}/"
    downloads = {link for link in home.links if "/releases/download/" in link}
    if any(not link.startswith(prefix) for link in downloads):
        raise ValueError(f"Every product download must pin {TAG}")
    return {link.removeprefix(prefix) for link in downloads}


def release_metadata():
    request = Request(API, headers=HEADERS)
    if token := environ.get("ZIPWIZ_RELEASE_API_TOKEN"):
        request.add_unredirected_header("Authorization", f"Bearer {token}")
    with urlopen(request, timeout=30) as response:
        release = json.load(response)
    if release["tag_name"] != TAG:
        raise ValueError(f"GitHub returned an unexpected release tag: {release['tag_name']}")
    return release


def check_release(expected):
    expected = expected | UPDATE_FILES
    release = release_metadata()
    if release["draft"] or release["prerelease"]:
        raise ValueError("The website must link a public stable release")
    assets = {asset["name"]: asset for asset in release["assets"]}
    if len(assets) != len(release["assets"]):
        raise ValueError("Duplicate release asset names")
    if expected != set(assets):
        raise ValueError(f"Missing release assets {sorted(expected - set(assets))}; "
                         f"unlisted assets {sorted(set(assets) - expected)}")
    for name, item in assets.items():
        if item["browser_download_url"] != f"{RELEASE}/releases/download/{TAG}/{name}":
            raise ValueError(f"Unexpected release download URL for {name}")
    published = read_checksums(assets["SHA256SUMS"])
    if published.keys() != expected - {"SHA256SUMS"}:
        raise ValueError("Published checksum manifest does not cover the download options")

    def verify_asset(name):
        actual = download_digest(assets[name])
        if actual != published[name]:
            raise ValueError(f"SHA256SUMS differs from the public download for {name}")
        return assets[name]["size"]

    with ThreadPoolExecutor(max_workers=4) as executor:
        byte_count = assets["SHA256SUMS"]["size"] + sum(executor.map(verify_asset, sorted(published)))
    api_digests = sum(bool(item.get("digest")) for item in assets.values())
    print(f"PASS {len(assets)} public assets streamed ({byte_count:,} bytes), "
          f"{len(published)} SHA256SUMS entries and {api_digests} GitHub API digests")


def read_checksums(item):
    manifest = download_digest(item, capture=True)
    checksums = {}
    for line in manifest.decode("utf-8-sig").splitlines():
        match = re.fullmatch(r"([a-fA-F0-9]{64}) [ *](.+)", line)
        if not match or match[2] in checksums:
            raise ValueError("Invalid line or duplicate name in published checksum manifest")
        checksums[match[2]] = match[1].lower()
    return checksums


def download_digest(item, *, capture=False):
    digest = sha256()
    size = 0
    content = bytearray() if capture else None
    with urlopen(Request(item["browser_download_url"], headers=HEADERS), timeout=45) as response:
        if response.status != 200:
            raise ValueError(f"Public release link returned HTTP {response.status}: {item['name']}")
        for chunk in iter(lambda: response.read(1024 * 1024), b""):
            size += len(chunk)
            if size > item["size"] or (capture and size > 65536):
                raise ValueError(f"Public release download exceeded its expected size: {item['name']}")
            digest.update(chunk)
            if content is not None:
                content.extend(chunk)
    if size != item["size"] or size == 0:
        raise ValueError(f"Public release download differs from its expected size: {item['name']}")
    actual = digest.hexdigest()
    if item.get("digest") and item["digest"].lower() != f"sha256:{actual}":
        raise ValueError(f"GitHub API digest differs from the public download for {item['name']}")
    return bytes(content) if content is not None else actual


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
    original_pages = {f"combinations/{name}": snapshot_path(name) for name in LAB_VIEWS}
    if not original_pages.keys() <= listed.keys():
        raise ValueError("The manifest must cover every historical dashboard")
    expected = listed.keys() | set(original_pages.values())
    if present != expected:
        raise ValueError(f"Unmanifested or missing mirror files: {sorted(present ^ expected)}")
    for path, digest in listed.items():
        source = snapshot / original_pages.get(path, path)
        if sha256(source.read_bytes()).hexdigest() != digest:
            raise ValueError(f"Research mirror checksum differs for {source.relative_to(snapshot)}")
    for path, receipt in original_pages.items():
        view = snapshot / path
        original = (snapshot / receipt).read_text(encoding="utf-8")
        if view.read_text(encoding="utf-8") != render_lab_view(view.name, original, view):
            raise ValueError(f"Branded dashboard differs from its verified research snapshot: {path}")
    print(f"PASS {len(listed)} research snapshot hashes and {len(original_pages)} dashboard views")


def check_product_receipts(site: Path, evidence: Path):
    results = site / "research" / "release"
    if not results.is_dir():
        return
    files = ("performance.csv", "performance-summary.csv")
    for name in files:
        if (results / name).read_bytes() != (evidence / name).read_bytes():
            raise ValueError(f"Product benchmark CSV differs from its measured evidence: {name}")
    print(f"PASS {len(files)} product CSVs preserve the exact measured bytes")
    identity = "performance-final-identity.json"
    if (evidence / identity).is_file() or (results / identity).is_file():
        if (results / identity).read_bytes() != (evidence / identity).read_bytes():
            raise ValueError("The published program identity receipt differs from the repository evidence")
        print("PASS published CLI identity receipt preserves the exact evidence bytes")


def available_for_pages(expected):
    try:
        release = release_metadata()
    except HTTPError as error:
        if error.code == 404:
            return None
        raise
    if release["draft"] or release["prerelease"]:
        return None
    ready = [
        item["name"] for item in release["assets"]
        if item["state"] == "uploaded"
        and item["size"] > 0
        and item["browser_download_url"] == f"{RELEASE}/releases/download/{TAG}/{item['name']}"
    ]
    return release if sorted(ready) == sorted(expected | UPDATE_FILES) else None


def optional_public_file(url):
    try:
        with urlopen(Request(url, headers=HEADERS), timeout=30) as response:
            return response.read().decode("utf-8-sig")
    except HTTPError as error:
        if error.code == 404:
            return None
        raise


def install_commands(release, *, staged_site=None):
    commands = {}
    source_ref = f"refs/tags/{TAG}" if release else SOURCE_REV
    source_flag = f"--tag {TAG}" if release else f"--rev {SOURCE_REV}"
    manifest = optional_public_file(f"{RAW_SOURCE}/{source_ref}/crates/cli/Cargo.toml")
    if manifest:
        package = tomllib.loads(manifest)
        if package["package"]["name"] == "zipwiz-cli" and [item["name"] for item in package["bin"]] == ["zwz"]:
            commands["cargo"] = f"cargo install --locked --git {RELEASE}.git {source_flag} zipwiz-cli"
    if not release:
        return commands

    assets = {asset["name"]: asset for asset in release["assets"]}
    checksums = read_checksums(assets["SHA256SUMS"])
    installer = assets["install.sh"]
    digest = checksums.get("install.sh")
    content = download_digest(installer, capture=True)
    if not digest or sha256(content).hexdigest() != digest:
        raise ValueError("The published installer differs from SHA256SUMS")
    if staged_site is not None:
        (staged_site / "install.sh").write_bytes(content)
    commands["desktop"] = (
        f'installer=$({CURL_INSTALL} {PAGES_INSTALLER})'
        f' && [ -n "$installer" ] && sh -c "$installer" sh --version {TAG}'
    )
    for platform, verifier in (("linux", "sha256sum"), ("macos", "shasum -a 256")):
        commands[platform] = desktop_install_command(installer["browser_download_url"], digest, verifier)

    if manifest := optional_public_file(SCOOP_MANIFEST):
        scoop = json.loads(manifest)
        if scoop.get("version") == TAG[1:] and "zwz.exe" in scoop.get("bin", []):
            if scoop_matches_release(scoop["architecture"], assets, checksums):
                commands["scoop"] = f"scoop install {SCOOP_MANIFEST}"
    return commands


def desktop_install_command(url, digest, verifier):
    return (
        '(zwz_installer=$(mktemp "${TMPDIR:-/tmp}/zipwiz-install.XXXXXXXX")'
        ' && trap \'rm -f -- "$zwz_installer"\' EXIT'
        f' && {CURL_INSTALL} {quote(url)} -o "$zwz_installer"'
        f' && zwz_checksum=$({verifier} "$zwz_installer")'
        f' && {{ [ "${{zwz_checksum%% *}}" = {quote(digest)} ]'
        r' || { printf "%s\n" "ZipWiz installer checksum did not match." >&2; exit 1; }; }'
        f' && sh "$zwz_installer" --version {quote(TAG)})'
    )


def scoop_matches_release(architecture, assets, checksums):
    for scoop_arch, release_arch in (("64bit", "x64"), ("arm64", "arm64")):
        asset_name = f"zipwiz-windows-{release_arch}-portable.zip"
        asset = assets[asset_name]
        entry = architecture.get(scoop_arch, {})
        digest = entry.get("hash", "").lower()
        if not digest or digest != checksums.get(asset_name) or entry.get("url") != asset["browser_download_url"]:
            return False
        if asset.get("digest") and asset["digest"].lower() != f"sha256:{digest}":
            return False
    return True


def show_install_commands(root: Path, commands):
    if not commands:
        return
    home = root / "index.html"
    content = home.read_text(encoding="utf-8")
    for kind, command in commands.items():
        slot = f'<pre id="{kind}-install-command"><code>'
        if f"{slot}</code>" not in content:
            raise ValueError(f"Expected an empty website command slot for {kind}")
        content = content.replace(f'id="{kind}-install" hidden', f'id="{kind}-install"')
        content = content.replace(f'{slot}</code>', f'{slot}{escape(command)}</code>')
    content = content.replace('aria-labelledby="install-commands-title" hidden', 'aria-labelledby="install-commands-title"')
    if "desktop" in commands:
        content = content.replace('id="installer-verification" hidden', 'id="installer-verification"')
    content = content.replace('id="install-commands-link" hidden', 'id="install-commands-link"')
    home.write_text(content, encoding="utf-8", newline="\n")


def stage_pending(root: Path):
    home = root / "index.html"
    content = home.read_text(encoding="utf-8")
    pending = f"""    <section class="shell section" id="download" aria-labelledby="download-title">
      <div class="section-title split">
        <h2 id="download-title">ZipWiz {TAG[1:]} release status</h2>
        <p>Downloads for Windows, Linux and macOS will appear here after the release packages pass their checks.</p>
      </div>
      <div class="actions">
        <a class="button primary" href="{RELEASE}/releases">Check GitHub releases</a>
        <a class="button secondary" href="{RELEASE}">Browse the source</a>
        <a class="button secondary" href="#install-commands" id="install-commands-link" hidden>Install the CLI from source</a>
      </div>
    </section>"""
    for section, replacement in (("download", pending), ("verify", "")):
        content, count = re.subn(
            rf'    <section [^>]*\bid="{section}"[^>]*>.*?    </section>', lambda _: replacement, content, flags=re.S,
        )
        if count != 1:
            raise ValueError(f"Expected one homepage section for #{section}")
    content = content.replace(">Download ZipWiz</a>", ">Check release status</a>")
    content = content.replace(f'Version {TAG[1:]} ·', f'Upcoming {TAG[1:]} ·')
    content = re.sub(r'^\s*"downloadUrl".*\n', '', content, flags=re.M)
    home.write_text(content, encoding="utf-8", newline="\n")

    research = root / "research" / "index.html"
    for page in sorted(root.rglob("*.html")):
        content = page.read_text(encoding="utf-8")
        content = content.replace(f"{RELEASE}/releases/tag/{TAG}", f"{RELEASE}/releases")
        for action in ("blob", "tree"):
            content = content.replace(f"{RELEASE}/{action}/{TAG}/", f"{RELEASE}/{action}/{SOURCE_REV}/")
        if f"{RELEASE}/releases/download/{TAG}/" in content:
            raise ValueError(f"Unpublished download remains linked in {page.relative_to(root)}")
        if page == research and not (research.parent / "release" / "index.html").is_file():
            content = re.sub(r'^.*>Release evidence files</a></li>\n', '', content, flags=re.M)
        content = re.sub(r'(href="(?:\.\./)*#download">)Download</a>', r'\1Release status</a>', content)
        page.write_text(content, encoding="utf-8", newline="\n")
    (root / "install.sh").unlink(missing_ok=True)
    print(f"PASS staged public website in release-pending mode for {TAG}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    repository_site = Path(__file__).resolve().parents[1] / "site"
    location = parser.add_mutually_exclusive_group()
    location.add_argument("--site-root", type=Path, help="Validate a local copy of the complete website")
    location.add_argument("--stage-for-pages", type=Path, help="Enable downloads only when the release is public")
    parser.add_argument("--published", action="store_true", help="Also stream and verify anonymous release downloads")
    args = parser.parse_args()
    root = (args.stage_for_pages or args.site_root or repository_site).resolve()
    if args.stage_for_pages and root.is_relative_to(repository_site.resolve()):
        parser.error("--stage-for-pages requires a separate site copy")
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
    check_metadata(root, pages)
    check_snapshot(root)
    check_product_receipts(root, repository_site.parent / "evidence")
    if args.published:
        check_release(expected)
    if args.stage_for_pages:
        published = available_for_pages(expected)
        if published:
            print(f"PASS staged public website with published downloads for {TAG}")
        else:
            stage_pending(root)
        commands = install_commands(published, staged_site=root)
        show_install_commands(root, commands)
        check_local(root)
        print(f"PASS available installation commands: {', '.join(commands) or 'none'}")


if __name__ == "__main__":
    main()


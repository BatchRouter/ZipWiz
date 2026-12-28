"""Verify the exact website desktop-install command on a fresh Linux or macOS account."""
from __future__ import annotations

import argparse
from html.parser import HTMLParser
import os
from pathlib import Path
import platform
import runpy
import subprocess
from tempfile import TemporaryDirectory, gettempdir
from urllib.request import Request, urlopen


class CommandBlock(HTMLParser):
    def __init__(self, path, command_id):
        super().__init__(convert_charrefs=True)
        self.command_id = command_id
        self.collecting = False
        self.parts = []
        self.feed(path.read_text(encoding="utf-8"))

    def handle_starttag(self, tag, attrs):
        if tag == "pre" and dict(attrs).get("id") == self.command_id:
            self.collecting = True

    def handle_endtag(self, tag):
        if tag == "pre":
            self.collecting = False

    def handle_data(self, data):
        if self.collecting:
            self.parts.append(data)


def must_be_absent(paths):
    for path in paths:
        if path.exists() or path.is_symlink():
            raise RuntimeError(f"Expected a fresh install location: {path}")


def exercise(home, system, command, tag, method):
    configured_data = Path(os.environ.get("XDG_DATA_HOME", home / ".local/share"))
    data = configured_data if configured_data.is_absolute() else home / ".local/share"
    managed = data / "com.batchrouter.ZipWiz"
    cli = home / ".local/bin/zwz"
    if system == "macos":
        app = home / "Applications/ZipWiz.app"
        desktop = app / "Contents/MacOS/zipwiz-desktop"
        hooks = [home / "Library/Services" / f"{action} with ZipWiz.workflow" for action in ("Compress", "Extract")]
        paths = [managed, cli, app, *hooks]
    else:
        desktop = home / ".local/bin/zipwiz-desktop"
        hooks = [data / "applications/com.batchrouter.ZipWiz.desktop"]
        paths = [managed, cli, desktop, *hooks]
    must_be_absent(paths)

    with TemporaryDirectory(prefix="zipwiz-website-install-") as workdir:
        work = Path(workdir)
        source = work / "sample"
        source.mkdir()
        content = b"Website install verification\n"
        (source / "readme.txt").write_bytes(content)
        try:
            subprocess.run(["sh", "-c", command], check=True, timeout=600, cwd=work)
            for executable in (desktop, cli):
                if not executable.is_file() or not os.access(executable, os.X_OK):
                    raise ValueError(f"Missing desktop or CLI executable: {executable}")
            if not all(hook.is_symlink() and hook.exists() for hook in hooks):
                raise ValueError("Desktop integration link is missing or unresolved")
            if system == "macos":
                subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True, timeout=60)
            version = subprocess.check_output([cli, "--version"], text=True, timeout=30).strip()
            if version != f"zwz {tag[1:]}":
                raise ValueError(f"Unexpected installed version: {version}")
            for arguments in (
                ["create", "sample.zwz", "sample", "--preset", "standard"],
                ["test", "sample.zwz"],
                ["extract", "sample.zwz", "restored"],
            ):
                subprocess.run([cli, *arguments], check=True, timeout=60, cwd=work)
            if (work / "restored/sample/readme.txt").read_bytes() != content:
                raise ValueError("The installed CLI restored different bytes")
        finally:
            if (managed / "owner").is_file():
                ending = ")" if command.endswith(")") else ""
                uninstall = command.removesuffix(")") + f" --uninstall{ending}"
                subprocess.run(["sh", "-c", uninstall], check=True, timeout=300, cwd=work)
                must_be_absent(paths)

    print(f"PASS {system} {platform.machine()} {tag} {method}, desktop integration, CLI restore and uninstall")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("staged_index", type=Path, help="Homepage produced by site-check.py --stage-for-pages")
    args = parser.parse_args()
    systems = {"Linux": "linux", "Darwin": "macos"}
    if platform.system() not in systems:
        parser.error("Use a fresh Linux or macOS account")
    system = systems[platform.system()]
    home = Path.home().resolve()
    if system == "macos" and (
        os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted"
    ):
        parser.error("Use a fresh GitHub-hosted macOS runner")
    if system == "linux":
        default_data = home / ".local/share"
        data = Path(os.environ.get("XDG_DATA_HOME", default_data)).resolve()
        temporary = Path(gettempdir()).resolve()
        if (
            not Path("/.dockerenv").is_file()
            or home != Path("/root")
            or data != default_data
            or temporary != Path("/tmp")
            or any(path.is_mount() for path in (home, home / ".local", data, temporary))
        ):
            parser.error("Use a disposable Docker container with its default home, data and temporary paths")
    program = runpy.run_path(str(Path(__file__).with_name("site-check.py")))
    release = program["available_for_pages"](program["ASSETS"])
    os.environ.pop("ZIPWIZ_RELEASE_API_TOKEN", None)
    commands = program["install_commands"](release)
    if "desktop" not in commands or system not in commands:
        raise ValueError("A verified public desktop install command is required")

    installer = next(asset for asset in release["assets"] if asset["name"] == "install.sh")
    released_bytes = program["download_digest"](installer, capture=True)
    staged = args.staged_index.with_name("install.sh")
    if staged.read_bytes() != released_bytes:
        raise ValueError("The staged website installer differs from the verified release bytes")
    preview = os.environ.get("GITHUB_EVENT_NAME") == "pull_request"
    if not preview:
        request = Request(program["PAGES_INSTALLER"], headers=program["HEADERS"])
        with urlopen(request, timeout=30) as response:
            if response.read(len(released_bytes) + 1) != released_bytes:
                raise ValueError("The public website installer differs from the verified release bytes")
        print("PASS public Pages installer matches the GitHub release")

    for kind, method in (("desktop", "website installer"), (system, "checksum-first installer")):
        rendered = "".join(CommandBlock(args.staged_index, f"{kind}-install-command").parts).strip()
        if rendered != commands[kind]:
            raise ValueError(f"The staged {method} command differs from the verified release command")
        if preview and kind == "desktop":
            # Pages still serves the previous version until this PR reaches main.
            # Exercise the same command with the verified release URL on PRs only.
            if rendered.count(program["PAGES_INSTALLER"]) != 1:
                raise ValueError("Expected one website installer URL")
            rendered = rendered.replace(program["PAGES_INSTALLER"], installer["browser_download_url"])
            method = "release installer before Pages deployment"
        exercise(home, system, rendered, program["TAG"], method)


if __name__ == "__main__":
    main()

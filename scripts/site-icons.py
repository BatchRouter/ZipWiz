"""Refresh the shared ZipWiz app and website icons from a DesignWiz checkout."""

import argparse
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--designwiz", type=Path, default=ROOT.parent / "DesignWiz")
parser.add_argument("--browser", required=True, type=Path, help="Chromium or Chrome executable")
args = parser.parse_args()
marks = args.designwiz / "marks"

with TemporaryDirectory(prefix="zipwiz-icons-") as directory:
    subprocess.run(
        [
            sys.executable, str(marks / "export.py"), "--browser", str(args.browser),
            "--out", directory, str(marks / "zipwiz.svg"),
        ],
        check=True,
    )
    for extension in ("png", "ico", "icns"):
        filename = f"zipwiz.{extension}"
        shutil.copyfile(Path(directory) / "native" / filename, ROOT / "site" / "assets" / filename)

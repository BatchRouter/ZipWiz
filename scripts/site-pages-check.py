"""What only the ZipWiz website checks. BuildWiz runs this with the built website in SITE.

A run that publishes stages the website first, so that downloads show only when the release is
public. Any other run checks the website as it is.
"""

import os
from pathlib import Path
import subprocess
import sys

mode = "--stage-for-pages" if os.environ.get("PUBLISH") == "true" else "--site-root"
subprocess.run(
    [sys.executable, "-B", str(Path(__file__).with_name("site-check.py")), mode, os.environ["SITE"]],
    check=True,
    env={**os.environ, "ZIPWIZ_RELEASE_API_TOKEN": os.environ.get("GH_TOKEN", "")},
)

"""Match immutable Windows release downloads to this workflow's Defender scan receipts."""

import argparse
import hashlib
import json
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("assets", type=Path)
    parser.add_argument("receipts", type=Path)
    parser.add_argument("--architecture", choices=("x64", "arm64"))
    args = parser.parse_args()
    for architecture in (args.architecture,) if args.architecture else ("x64", "arm64"):
        receipt = args.receipts / f"defender-windows-{architecture}" / "defender.json"
        scan = json.loads(receipt.read_text(encoding="utf-8-sig"))
        if (scan.get("architecture") != architecture or scan.get("result") != "clean"
                or scan.get("detection_count") != 0 or scan.get("defender_mode") != "Normal"
                or scan.get("real_time_protection") is not True):
            raise SystemExit(f"An active, clean Defender scan is required for Windows {architecture}.")
        expected = {f"zipwiz-windows-{architecture}-{suffix}"
                    for suffix in ("setup.exe", "portable.zip", "cli.zip")}
        if set(scan["assets"]) != expected:
            raise SystemExit(f"The Windows {architecture} receipt does not cover every release asset.")
        for name in sorted(expected):
            with (args.assets / name).open("rb") as asset:
                digest = hashlib.file_digest(asset, "sha256").hexdigest()
            if digest != scan["assets"][name].lower():
                raise SystemExit(f"Windows release asset differs from the Defender-scanned candidate: {name}")
            print(f"Defender scan verified for {name}.")


if __name__ == "__main__":
    main()

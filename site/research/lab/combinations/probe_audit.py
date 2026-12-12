"""Size-only diagnostic: how much evidence does the single-file selector need?"""

import argparse
import csv
from pathlib import Path
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--lab", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    methods = ["path-256k-zstd3", "file-zstd3", "path-solid-store",
               "file-zstd3-sao-shuffle28-header28", "path-256k-zstd3-delta4-lag16-shuffle4"]
    with args.out.open("x", encoding="utf-8", newline="") as sink:
        writer = csv.writer(sink)
        writer.writerow(["case", "window_bytes", "sample_input_bytes", "config", "archive_bytes"])
        for case in ["silesia-sao", "silesia-dickens", "silesia-samba", "numeric"]:
            member, = [f for f in (args.root / case).rglob("*") if f.is_file()]
            data = member.read_bytes()
            for width in [2048, 8192, 32768, 131072]:
                with tempfile.TemporaryDirectory(prefix="zipwiz-probe-") as work:
                    work = Path(work)
                    source = work / "source"
                    source.mkdir()
                    for i in range(4):
                        target = len(data) // 8 * (2 * i + 1)
                        pos = min(target, len(data) - width) // 112 * 112
                        (source / f"p{i}").write_bytes(data[pos:pos + width])
                    for j, config in enumerate(methods):
                        archive = work / f"{j}.archive"
                        restored = work / f"{j}.restored"
                        subprocess.run([args.lab, "create", config, source, archive], check=True,
                                       stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
                        subprocess.run([args.lab, "extract", archive, restored], check=True,
                                       stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
                        for sample in sorted(source.iterdir()):
                            if sample.read_bytes() != (restored / sample.name).read_bytes():
                                raise ValueError(f"{case}/{config} changed the sample")
                        writer.writerow([case, width, 4 * width, config, archive.stat().st_size])


if __name__ == "__main__":
    main()

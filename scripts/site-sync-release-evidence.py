"""Render the release benchmark receipt without mixing in experimental lab results."""
from __future__ import annotations

import argparse
from collections import defaultdict
import csv
from html import escape
import json
from pathlib import Path
import re
from shutil import copyfile
from statistics import median, median_low

FILES = (
    "performance.csv",
    "performance-summary.csv",
    "performance-host.json",
    "performance-fixtures.json",
)
CASES = {
    "ripgrep": "ripgrep source tree",
    "dwd-hamburg": "Hamburg weather records",
    "curl": "curl source tree",
    "nushell": "Nushell source tree",
}
TOOLS = {"zipwiz": "ZipWiz", "7zip": "7-Zip Extra", "bsdtar": "Windows bsdtar"}
PRIVATE_MARKERS = re.compile(
    r"(?i)(?:[A-Z]:[\\/]+Users[\\/]+|/mnt/[a-z]/Users/|"
    r"\.codex[\\/]+worktrees|/home/(?!runner\b|user\b|example\b)[A-Za-z0-9._-]+/)"
)


def csv_rows(path: Path):
    with path.open(newline="", encoding="utf-8-sig") as file:
        return list(csv.DictReader(file))


def read_evidence(evidence: Path, expected_digest: str | None):
    for name in FILES:
        if PRIVATE_MARKERS.search((evidence / name).read_text(encoding="utf-8-sig")):
            raise ValueError(f"{name} contains a local path")
    host = json.loads((evidence / "performance-host.json").read_text(encoding="utf-8-sig"))
    build = host["tools"]["zipwiz"]
    digest = build["binary_sha256"].lower()
    if not re.fullmatch(r"[a-f0-9]{64}", digest):
        raise ValueError("Invalid ZipWiz executable SHA-256")
    if expected_digest and expected_digest != digest:
        raise ValueError("Measured executable differs from the supplied release SHA-256")
    if host["protocol"] != "zipwiz-product-v1" or not build["version"].startswith("zipwiz 0.1.0"):
        raise ValueError("Expected the ZipWiz v0.1.0 product measurement")

    profiles = {profile["id"] for profile in host["profiles"]}
    rows = csv_rows(evidence / "performance-summary.csv")
    trials = defaultdict(list)
    for trial in csv_rows(evidence / "performance.csv"):
        if trial["phase"] == "measured":
            trials[trial["case"], trial["method"]].append(trial)
    cells = {(row["case"], row["method"]) for row in rows}
    if cells != set(trials) or cells != {(case, recipe) for case in CASES for recipe in profiles}:
        raise ValueError("Summary does not match the measured fixture and profile matrix")
    for row in rows:
        key = row["case"], row["method"]
        observed = trials[key]
        valid = [trial for trial in observed if trial["verified"].casefold() in {"1", "true"}]
        if len(observed) != host["rounds"] or len(valid) != int(row["verified_rounds"]):
            raise ValueError(f"Trial counts differ for {key}")
        if len(valid) == len(observed):
            if row["status"] != "ok":
                raise ValueError(f"Complete trial group marked incomplete for {key}")
            measures = (
                ("archive_bytes", median_low),
                ("create_ns", median),
                ("restore_ns", median),
            )
            for field, summary in measures:
                if float(row[field]) != summary(int(item[field]) for item in valid):
                    raise ValueError(f"Size or timing summary differs from raw trials for {key}")
        elif row["status"] != "incomplete":
            raise ValueError(f"Failed trial group marked complete for {key}")
    return host, rows


def cell(value) -> str:
    return f"<td>{escape(str(value))}</td>"


def format_result(row):
    recipe = escape(row["method"])
    values = [TOOLS[row["tool"]]]
    if row["status"] == "ok":
        values.extend([
            f"{int(row['archive_bytes']):,}",
            f"{float(row['create_ns']) / 1e6:,.2f}",
            f"{float(row['restore_ns']) / 1e6:,.2f}",
        ])
    else:
        values.extend(["Unavailable", "Unavailable", "Unavailable"])
    values.append(f"{row['verified_rounds']} / {row['measured_rounds']}")
    return f'<tr><th scope="row"><code>{recipe}</code></th>' + "".join(map(cell, values)) + "</tr>"


def sections(rows):
    for key, label in CASES.items():
        group = [row for row in rows if row["case"] == key]
        descriptions = {(int(row["file_count"]), int(row["input_bytes"])) for row in group}
        if len(descriptions) != 1:
            raise ValueError(f"Unexpected fixture identity for {key}")
        count, size = descriptions.pop()
        heading = escape(label)
        yield f"""<section class="section" id="{key}" aria-labelledby="{key}-heading">
  <h2 id="{key}-heading">{heading}</h2>
  <p class="fineprint">{count:,} input files · {size:,} input bytes</p>
  <div class="table-wrap" role="region" aria-label="{heading} benchmark results" tabindex="0">
    <table>
      <thead><tr><th scope="col">Profile</th><th scope="col">Program</th><th scope="col">Archive bytes</th>
      <th scope="col">Create ms</th><th scope="col">Restore ms</th><th scope="col">Verified rounds</th></tr></thead>
      <tbody>{''.join(map(format_result, group))}</tbody>
    </table>
  </div>
</section>"""


def render(host, rows):
    tool = host["tools"]["zipwiz"]
    nav = "".join(f'<a href="#{key}">{escape(label)}</a>' for key, label in CASES.items())
    links = (
        ("performance.csv", "Raw trials"),
        ("performance-summary.csv", "Summary CSV"),
        ("performance-host.json", "Host, tool hashes and command profiles"),
        ("performance-fixtures.json", "Fixture identities"),
    )
    receipts = "".join(f'<li><a href="{file}">{label}</a></li>' for file, label in links)
    return f"""<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="theme-color" content="#171122">
  <meta name="description" content="Measured ZipWiz CLI archive sizes, create and restore times on four frozen fixtures.">
  <link rel="canonical" href="https://batchrouter.github.io/ZipWiz/research/release/">
  <link rel="icon" href="../../assets/zipwiz.png" type="image/png">
  <link rel="stylesheet" href="../../assets/site.css">
  <title>ZipWiz v0.1.0 CLI measurements</title>
</head>
<body>
  <a class="skip" href="#main">Skip to content</a>
  <header class="masthead">
    <nav class="shell masthead-inner" aria-label="Main navigation">
      <a class="brand" href="../../"><img src="../../assets/zipwiz.png" width="32" height="32" alt="">ZipWiz</a>
      <div class="nav-links"><a href="../">Research</a><a href="../../#formats">Formats</a><a class="nav-action" href="../../#download">Download</a></div>
    </nav>
  </header>
  <main class="shell" id="main" tabindex="-1">
    <header class="research-header">
      <h1>ZipWiz v0.1.0 CLI measurements</h1>
      <p class="intro">Complete output bytes and median create and restore times across four fixed inputs on a Windows benchmark host.</p>
      <p class="fineprint">Measured binary <code>{escape(tool["version"])}</code> · SHA-256 <code>{escape(tool["binary_sha256"])}</code></p>
      <div class="releases" aria-label="Workloads">{nav}</div>
    </header>
    <div class="research-panel">
      <h2>How to read these numbers</h2>
      <p>The verified rounds restored the original names and file bytes. Compare times between profiles on the same input. Sizes include the complete archive and its own format overhead. All settings use unencrypted archives.</p>
      <p>These are the fixed comparison settings and datasets used for this CLI. The <a href="../">research lab</a> has its own binary, fixtures and timing protocol.</p>
      <p><a href="https://github.com/BatchRouter/ZipWiz/blob/v0.1.0/docs/performance.md">Full methodology and reproduction instructions</a></p>
      <ul class="links">{receipts}</ul>
    </div>
    {''.join(sections(rows))}
  </main>
  <footer class="footer"><div class="shell footer-inner"><a class="brand" href="../../">ZipWiz</a><a href="https://batchrouter.com">BatchRouter</a></div></footer>
</body>
</html>
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    root = Path(__file__).resolve().parents[1]
    parser.add_argument("--evidence", type=Path, default=root / "evidence")
    parser.add_argument("--out", type=Path, default=root / "site" / "research" / "release")
    parser.add_argument("--expect-cli-sha256", help="Expected SHA-256 of the packaged CLI")
    args = parser.parse_args()
    digest = args.expect_cli_sha256.lower() if args.expect_cli_sha256 else None
    host, rows = read_evidence(args.evidence, digest)
    document = render(host, rows)
    args.out.mkdir(parents=True, exist_ok=True)
    for name in FILES:
        copyfile(args.evidence / name, args.out / name)
    (args.out / "index.html").write_text(document, encoding="utf-8", newline="\n")
    print(f"Published {len(rows)} profile summaries from the verified release receipts")


if __name__ == "__main__":
    main()


"""Render the release benchmark receipt without mixing in experimental lab results."""
from __future__ import annotations

import argparse
from collections import defaultdict
import csv
from fractions import Fraction
from hashlib import sha256
from html import escape
import json
from pathlib import Path
import re
from shutil import copyfile
from statistics import median, median_low

from site_research_views import preserve_presentation

FILES = (
    "performance.csv",
    "performance-summary.csv",
    "performance-host.json",
    "performance-fixtures.json",
)
FINAL_IDENTITY = "performance-final-identity.json"
RELEASE = "https://github.com/BatchRouter/ZipWiz"
CASES = {
    "ripgrep": "ripgrep 14.1.1 source tree",
    "dwd-hamburg": "Hamburg weather projection",
    "curl": "curl 8.12.1 source tree",
    "nushell": "Nushell 0.102.0 source tree",
}
TOOLS = {"zipwiz": "ZipWiz", "7zip": "7-Zip Extra", "bsdtar": "Windows bsdtar"}
METRICS = (
    ("archive_bytes", median_low),
    ("create_ns", median),
    ("restore_ns", median),
)
FAILED_STAGE = {
    "create-timeout": "Creation timed out",
    "restore-timeout": "Restore timed out",
    "create-failed": "Creation failed",
    "restore-failed": "Restore failed",
    "verify-failed": "Verification failed",
}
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
    fixtures = json.loads((evidence / "performance-fixtures.json").read_text(encoding="utf-8-sig"))["fixtures"]
    build = host["tools"]["zipwiz"]
    digest = build["binary_sha256"].lower()
    if not re.fullmatch(r"[a-f0-9]{64}", digest):
        raise ValueError("Invalid ZipWiz executable SHA-256")
    if expected_digest and expected_digest != digest:
        raise ValueError("Measured executable differs from the supplied release SHA-256")
    if host["protocol"] != "zipwiz-product-v1" or not re.fullmatch(r"(?:zipwiz|zwz) 0\.1\.0", build["version"]):
        raise ValueError("Expected the ZipWiz v0.1.0 product measurement")

    profiles = {profile["id"]: profile["tool"] for profile in host["profiles"]}
    rows = csv_rows(evidence / "performance-summary.csv")
    trials = defaultdict(list)
    for trial in csv_rows(evidence / "performance.csv"):
        if trial["phase"] == "measured":
            trials[trial["case"], trial["method"]].append(trial)
    cells = {(row["case"], row["method"]) for row in rows}
    if fixtures.keys() != CASES.keys() or len(cells) != len(rows) or cells != set(trials) or cells != {
        (case, recipe) for case in CASES for recipe in profiles
    }:
        raise ValueError("Summary does not match the measured fixture and profile matrix")
    for row in rows:
        key = row["case"], row["method"]
        observed = trials[key]
        valid = [trial for trial in observed if trial["verified"].casefold() in {"1", "true"}]
        fixture = fixtures[row["case"]]
        archive_input = (str(fixture["file_count"]), str(fixture["raw_bytes"]), fixture["source"]["partition"])
        if any((item["file_count"], item["input_bytes"], item["partition"]) != archive_input
               for item in [row, *observed]):
            raise ValueError(f"Fixture size, count or partition differs for {key}")
        source_digest = fixture["path_order_tree_sha256"]
        if (any(trial["input_tree_sha256"] != source_digest for trial in observed)
                or any(trial["restored_tree_sha256"] != source_digest for trial in valid)):
            raise ValueError(f"Source or restored fixture checksum differs for {key}")
        if (
            row["tool"] != profiles[row["method"]]
            or any(trial["tool"] != row["tool"] for trial in observed)
            or sorted(int(trial["round"]) for trial in observed) != list(range(1, host["rounds"] + 1))
            or len(observed) != int(row["measured_rounds"])
            or len(valid) != int(row["verified_rounds"])
        ):
            raise ValueError(f"Trial counts differ for {key}")
        if len(valid) == len(observed):
            if row["status"] != "ok":
                raise ValueError(f"Complete trial group marked incomplete for {key}")
            for field, summary in METRICS:
                measure = Fraction(row[field])
                if measure <= 0 or measure != summary(int(item[field]) for item in valid):
                    raise ValueError(f"Size or timing summary differs from raw trials for {key}")
        else:
            if row["status"] != "incomplete":
                raise ValueError(f"Failed trial group marked complete for {key}")
            labels = {FAILED_STAGE.get(trial["status"], "Trial failed") for trial in observed if trial not in valid}
            row["failure_detail"] = ", ".join(sorted(labels))
    return host, rows


def read_final_identity(evidence: Path, host):
    path = evidence / FINAL_IDENTITY
    if not path.is_file():
        return None
    content = path.read_text(encoding="utf-8-sig")
    if PRIVATE_MARKERS.search(content):
        raise ValueError(f"{FINAL_IDENTITY} contains a local path")
    identity = json.loads(content)
    package = identity["package_provenance"]
    cli_url = f"{RELEASE}/releases/download/v0.1.0/zipwiz-windows-x64-cli.zip"
    if (
        identity["measured_zipwiz_sha256"] != host["tools"]["zipwiz"]["binary_sha256"]
        or identity["measured_receipt_sha256"] != sha256((evidence / "performance.csv").read_bytes()).hexdigest()
        or identity["measured_receipt_representation"] != "original-windows-crlf"
        or package["tag"] != "v0.1.0"
        or package["cli_package_url"] != cli_url
        or identity["final_zipwiz_version"] != "zwz 0.1.0"
        or identity["final_executable"] != "zwz.exe"
        or package["cli_executable_name"] != "zwz.exe"
        or identity["final_zipwiz_sha256"] != package["cli_executable_sha256"]
        or any(not re.fullmatch(r"[a-f0-9]{64}", package[key])
               for key in ("cli_package_sha256", "cli_executable_sha256"))
    ):
        raise ValueError("Final package provenance differs from the measured release evidence")

    profiles = {profile["id"] for profile in host["profiles"] if profile["tool"] == "zipwiz"}
    expected_cells = {(case, profile) for case in CASES for profile in profiles}
    checks = identity["cases"]
    if len(checks) != len(expected_cells) or {(check["case"], check["method"]) for check in checks} != expected_cells:
        raise ValueError("Final binary identity receipt does not cover every native profile and fixture")
    measured = defaultdict(set)
    for row in csv_rows(evidence / "performance.csv"):
        if row["phase"] == "measured" and row["verified"] == "1" and row["method"] in profiles:
            measured[row["case"], row["method"]].add((int(row["archive_bytes"]), row["archive_sha256"]))
    for check in checks:
        key = check["case"], check["method"]
        actual = (check["archive_bytes"], check["archive_sha256"])
        expected = (check["expected_archive_bytes"], check["expected_archive_sha256"])
        flags = ("identical", "verified", "archive_bytes_identical", "all_timestamps_identical")
        if actual != expected or actual not in measured[key] or not all(check[field] for field in flags):
            raise ValueError(f"The published binary did not reproduce the measured archive for {key}")
    return identity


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
    rounds = f"{row['verified_rounds']} / {row['measured_rounds']}"
    if "failure_detail" in row:
        rounds += f" · {row['failure_detail']}"
    values.append(rounds)
    return f'<tr><th scope="row"><code>{recipe}</code></th>' + "".join(map(cell, values)) + "</tr>"


def rank_profiles(rows):
    results = defaultdict(dict)
    for row in rows:
        if row["status"] == "ok":
            results[row["method"]][row["case"]] = row
    complete = {name: runs for name, runs in results.items() if runs.keys() == CASES.keys()}
    if not complete:
        return []
    best = {
        (case, field): min(Fraction(runs[case][field]) for runs in complete.values())
        for case in CASES
        for field, _ in METRICS
    }
    ranking = []
    for name, runs in complete.items():
        metrics = [
            100 * sum(best[case, field] / Fraction(runs[case][field]) for case in CASES) / len(CASES)
            for field, _ in METRICS
        ]
        tool = next(iter(runs.values()))["tool"]
        ranking.append((sum(metrics) / len(metrics), name, tool, metrics))
    return sorted(ranking, key=lambda member: (-member[0], member[1]))


def leaderboard(rows):
    ranking = rank_profiles(rows)
    if not ranking:
        return """<section class="section leaderboard" id="rankings" aria-labelledby="rankings-heading">
  <h2 id="rankings-heading">Profile rankings</h2>
  <p>No profile has verified measurements on all four fixtures.</p>
</section>"""
    best, worst = ranking[0][0], ranking[-1][0]
    shown = []
    previous = None
    for position, (raw, profile, tool, metrics) in enumerate(ranking, start=1):
        if raw != previous:
            place = position
            previous = raw
        score = 100 if best == worst else 100 * (raw - worst) / (best - worst)
        values = [TOOLS[tool], f"{float(score):.2f}", *(f"{float(value):.2f}" for value in metrics)]
        shown.append(
            "<tr>" + cell(place) + f'<th scope="row"><code>{escape(profile)}</code></th>'
            + "".join(map(cell, values)) + "</tr>"
        )
    table_header = """<thead><tr><th scope="col">Rank</th><th scope="col">Profile</th><th scope="col">Program</th>
      <th scope="col">Overall score</th><th scope="col">Size points</th><th scope="col">Create points</th>
      <th scope="col">Restore points</th></tr></thead>"""
    table = "".join(shown[:5])
    remaining = shown[5:]
    other_scores = ""
    if remaining:
        other_scores = f"""<details class="score-details">
    <summary>Show remaining {len(remaining)} scores</summary>
    <div class="table-wrap score-table" role="region" aria-label="Remaining profile scores" tabindex="0">
      <table>{table_header}<tbody>{''.join(remaining)}</tbody></table>
    </div>
  </details>"""
    excluded = [row for row in rows if row["status"] == "incomplete"]
    exclusions = "".join(
        f'<li><code>{escape(row["method"])}</code> · {escape(CASES[row["case"]])} · '
        f'{escape(row["failure_detail"])}</li>'
        for row in excluded
    )
    excluded_table = f'<ul class="unranked-profiles" aria-label="Unranked profiles">{exclusions}</ul>' if exclusions else ""
    return f"""<section class="section leaderboard" id="rankings" aria-labelledby="rankings-heading">
  <h2 id="rankings-heading">Top {min(len(shown), 5)} profiles</h2>
  <p class="fineprint">{len(ranking)} of {len({row["method"] for row in rows})} profiles qualified across four fixtures.
  Scores are relative to the qualifying profiles. The highest total scores 100 and the lowest scores 0.</p>
  <div class="table-wrap score-table" role="region" aria-label="Profile scores" tabindex="0">
    <table>{table_header}<tbody>{table}</tbody></table>
  </div>
  {other_scores}
  {excluded_table}
  <details class="read-method">
    <summary>How the scores are calculated</summary>
    <p class="fineprint">For each fixture and metric, divide the best observed value among qualifying profiles by the profile’s value
      and multiply by 100. The table shows the mean points across the four equally weighted fixtures for each metric.</p>
    <p class="fineprint">Average the size, creation and restore points equally for the raw total, then rescale it as
      100 × (raw total − lowest total) / (highest total − lowest total). If all totals tie, each qualifying profile scores 100.
      Equal unrounded totals share a rank and sort by profile ID.</p>
    <p class="fineprint">{len({row["tool"] for row in rows})} programs supplied these profiles. Settings from the same program can appear
      more than once. Profiles with failed or untimed rounds are unranked. The <a href="../lab/combinations/benchmarks.html#results">CoreWiz benchmark explorer</a>
      covers a separate study with 53 executable labels.</p>
  </details>
</section>"""


def sections(rows):
    for key, label in CASES.items():
        group = [row for row in rows if row["case"] == key]
        descriptions = {(int(row["file_count"]), int(row["input_bytes"]), row["partition"]) for row in group}
        if len(descriptions) != 1:
            raise ValueError(f"Unexpected fixture identity for {key}")
        count, size, partition = descriptions.pop()
        heading = escape(label)
        input_count = f"{count:,} input file" + ("s" if count != 1 else "")
        role = {"development": "Development fixture", "holdout": "Held-out fixture"}[partition]
        yield f"""<section class="section" id="{key}" aria-labelledby="{key}-heading">
  <h2 id="{key}-heading">{heading}</h2>
  <p class="fineprint">{input_count} · {size:,} input bytes · {role}</p>
  <div class="table-wrap" role="region" aria-label="{heading} benchmark results" tabindex="0">
    <table>
      <thead><tr><th scope="col">Profile</th><th scope="col">Program</th><th scope="col">Archive bytes</th>
      <th scope="col">Create (ms)</th><th scope="col">Restore (ms)</th><th scope="col">Verified rounds</th></tr></thead>
      <tbody>{''.join(map(format_result, group))}</tbody>
    </table>
  </div>
</section>"""


def render(host, rows, identity=None):
    tool = host["tools"]["zipwiz"]
    nav = "".join(f'<a href="#{key}">{escape(label)}</a>' for key, label in CASES.items())
    links = (
        ("performance.csv", "Raw trials"),
        ("performance-summary.csv", "Summary CSV"),
        ("performance-host.json", "Host, tool hashes and command profiles"),
        ("performance-fixtures.json", "Fixture identities"),
    )
    receipts = "".join(f'<li><a href="{file}">{label}</a></li>' for file, label in links)
    report_ref = "main" if identity else "v0.1.0"
    identity_note = ""
    if identity:
        matches = len(identity["cases"])
        digest = escape(identity["final_zipwiz_sha256"])
        identity_note = f"""<p>The public Windows x64 <code>zwz.exe</code> reproduced all {matches} native archive
        outputs byte for byte and verified the restored paths, file bytes and modification times. Executable
        SHA-256 <code>{digest}</code>. The timings on this page refer to the earlier measured build above.</p>
      <p>The CSV downloads preserve the original Windows CRLF bytes used in the verification hashes. The release tag
        stores the same recorded data with LF line endings.</p>
      <p><a href="{FINAL_IDENTITY}">Published Windows CLI identity receipt</a> ·
        <a href="{RELEASE}/blob/main/evidence/{FINAL_IDENTITY}">Receipt in the repository</a></p>"""
    return f"""<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="theme-color" content="#0e1a20">
  <meta name="description" content="Measured ZipWiz CLI archive sizes, create and restore times on four frozen fixtures.">
  <link rel="canonical" href="https://batchrouter.github.io/ZipWiz/research/release/">
  <link rel="icon" href="../../assets/zipwiz.png" type="image/png">
  <link rel="stylesheet" href="../../assets/site.css">
  <title>ZipWiz v0.1.0 CLI measurements</title>
</head>
<body>
  <!-- wiz:header -->
  <a class="skip" href="#main">Skip to content</a>
  <header class="masthead">
    <nav class="shell masthead-inner" aria-label="Main navigation">
      <a class="brand" href="../../"><img src="../../assets/zipwiz.png" width="32" height="32" alt="">ZipWiz</a>
      <div class="nav-links"><a href="../">Research</a><a href="../../#formats">Formats</a><a class="nav-action" href="../../#download">Download</a></div>
    </nav>
  </header>
  <!-- /wiz:header -->
  <main class="shell measurement-results" id="main" tabindex="-1">
    <header class="research-header">
      <p class="research-crumb"><a href="../">Research overview</a></p>
      <h1>ZipWiz 0.1.0 CLI benchmark</h1>
      <p class="intro measurement-intro">Compare complete archive sizes and median creation and restore times on four fixed inputs.
        The timed ZipWiz executable was a Windows x64 release candidate.</p>
      <nav class="measurement-nav" aria-label="Measurement sections">
        <a href="#rankings">Rankings</a><a href="#method">Method and receipts</a>{nav}
      </nav>
    </header>
    {leaderboard(rows)}
    <section class="research-panel" id="method" aria-labelledby="method-title">
      <h2 id="method-title">Method and receipts</h2>
      <p>Measured build {escape(host["build_label"])} · SHA-256 <code>{escape(tool["binary_sha256"])}</code></p>
      <p>Each profile ran {host["warmups"]} warmup and {host["rounds"]} measured rounds per input, with a {host["timeout_seconds_per_command"]}-second limit for each command. The verified rounds restored the original names and file bytes. Timing covers each CLI operation, including process startup. Sizes include the complete archive and its own format overhead. All settings use unencrypted archives.</p>
      {identity_note}
      <p><a href="{RELEASE}/blob/{report_ref}/docs/performance.md">Full methodology and reproduction instructions</a></p>
      <ul class="links">{receipts}</ul>
    </section>
    {''.join(sections(rows))}
  </main>
  <!-- wiz:footer -->
  <footer class="footer"><div class="shell footer-inner"><a class="brand" href="../../">ZipWiz</a><a href="https://batchrouter.com">BatchRouter</a></div></footer>
  <!-- /wiz:footer -->
</body>
</html>
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    root = Path(__file__).resolve().parents[1]
    parser.add_argument("--evidence", type=Path, default=root / "evidence")
    parser.add_argument("--out", type=Path, default=root / "site" / "research" / "release")
    parser.add_argument("--expect-cli-sha256", help="Expected SHA-256 of the tested CLI executable")
    args = parser.parse_args()
    digest = args.expect_cli_sha256.lower() if args.expect_cli_sha256 else None
    host, rows = read_evidence(args.evidence, digest)
    identity = read_final_identity(args.evidence, host)
    template = root / "site" / "research" / "release" / "index.html"
    document = preserve_presentation(render(host, rows, identity), template)
    args.out.mkdir(parents=True, exist_ok=True)
    files = (*FILES, FINAL_IDENTITY) if identity else FILES
    for name in files:
        copyfile(args.evidence / name, args.out / name)
    (args.out / "index.html").write_text(document, encoding="utf-8", newline="\n")
    print(f"Published {len(rows)} profile summaries from the verified release receipts")


if __name__ == "__main__":
    main()


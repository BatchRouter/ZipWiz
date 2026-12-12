"""Score matching benchmark cohorts and compare fixed profiles across workloads."""

from collections import Counter, defaultdict
import csv
import html
import math
from pathlib import Path
import sys


PRESETS = {"Balanced": (50, 25, 25), "Fast creation": (25, 55, 20),
           "Frequent restore": (45, 10, 45), "Smallest": (100, 0, 0)}
FINALS = "Windows program finals"
SCALE_SUBSETS = {("Stock archive profiles", "enwik8")}
METRICS = ("bytes", "enc", "dec")
COMPONENTS = ("size_component", "create_component", "restore_component")
PROFILE_FIELDS = ("lane", "case", "input_bytes", "program", "profile", "format", "bytes",
                  "create_ms", "restore_ms", "n", *COMPONENTS,
                  *(column for name in PRESETS for column in (name, f"{name} utility")))
PROGRAM_FIELDS = ("lane", "case", "input_bytes", "preset", "program", "profile", "format",
                  "position", "score", "utility")


def geometric(fractions, weights):
    total = sum(weights)
    return 100 * math.exp(sum(w / total * math.log(v) for v, w in zip(fractions, weights) if w))


def same_utility(a, b):
    return abs(a - b) <= sys.float_info.epsilon * 16 * max(abs(a), abs(b))


def relative_score(value, best, worst):
    if same_utility(best, worst) or same_utility(value, best):
        return 100.0
    if same_utility(value, worst):
        return 0.0
    return 100 * (value - worst) / (best - worst)


def scoring_program(row):
    if row.get("programLeaderboardEligible") is True:
        return row.get("primaryProgram")
    return None


def eligible_row(row):
    return (row.get("verified") is True
            and row.get("coverageKind") != "shell-engine"
            and row.get("scope") != "extract-only"
            and isinstance(row.get("n"), int) and row["n"] >= 2
            and all(isinstance(row.get(key), (int, float)) and math.isfinite(row[key]) and row[key] > 0
                    for key in ("input", *METRICS)))


def scored_cohorts(data):
    groups = defaultdict(list)
    for row in data["rows"]:
        if eligible_row(row):
            groups[row["lane"], row["case"], row["input"]].append(row)
    for key, entries in sorted(groups.items()):
        if len({(row.get("primaryProgram") or row["family"], row["format"], row["method"])
                for row in entries}) < 2:
            continue
        minima = [min(row[metric] for row in entries) for metric in METRICS]
        profiles = []
        for row in entries:
            fractions = [minimum / row[metric] for minimum, metric in zip(minima, METRICS)]
            program = scoring_program(row)
            output_format = row["format"]
            if row.get("inputFraming") == "pax-tar":
                output_format = output_format.removeprefix("TAR + ")
            profiles.append({
                "program": program or row.get("primaryProgram") or row["family"],
                "eligible_program": program,
                "profile": row["method"],
                "format": row["format"],
                "output_format": output_format,
                "binary": row.get("binarySha256"),
                "bytes": row["bytes"],
                "create_ms": row["enc"],
                "restore_ms": row["dec"],
                "n": row["n"],
                **{name: 100 * fraction for name, fraction in zip(COMPONENTS, fractions)},
                "utilities": {name: geometric(fractions, weights) for name, weights in PRESETS.items()},
            })
        yield key, profiles


def profile_scores(profiles, preset):
    ordered = sorted(profiles, key=lambda row: -row["utilities"][preset])
    return rank_profiles(ordered, preset)


def program_scores(profiles, preset):
    winners = {}
    for row in sorted(profiles, key=lambda row: -row["utilities"][preset]):
        program = row["eligible_program"]
        if program and program not in winners:
            winners[program] = row
    if len(winners) == 1:
        row, = winners.values()
        return [ranked_row(row, preset, None, None)]
    return rank_profiles(list(winners.values()), preset)


def ranked_row(row, preset, position, score):
    return {key: row[key] for key in ("program", "profile", "format")} | {
        "position": position, "score": score, "utility": row["utilities"][preset],
    }


def rank_profiles(ordered, preset):
    if not ordered:
        return []
    best = ordered[0]["utilities"][preset]
    worst = ordered[-1]["utilities"][preset]
    ranking = []
    position = 1
    anchor = best
    for index, row in enumerate(ordered, 1):
        value = row["utilities"][preset]
        if not same_utility(value, anchor):
            position, anchor = index, value
        ranking.append(ranked_row(row, preset, position, relative_score(anchor, best, worst)))
    return ranking


def individual_scores(data):
    for (lane, case, input_bytes), profiles in scored_cohorts(data):
        normalized = {}
        for name in PRESETS:
            ordered = sorted(profiles, key=lambda row: -row["utilities"][name])
            normalized[name] = {fixed_key(row): item["score"]
                                for row, item in zip(ordered, rank_profiles(ordered, name))}
        for row in profiles:
            result = dict(lane=lane, case=case, input_bytes=input_bytes)
            result.update({k: row[k] for k in PROFILE_FIELDS if k in row})
            for name, utility in row["utilities"].items():
                result[name] = normalized[name][fixed_key(row)]
                result[f"{name} utility"] = utility
            yield result


def per_case_program_scores(data):
    for (lane, case, input_bytes), profiles in scored_cohorts(data):
        for preset in PRESETS:
            for row in program_scores(profiles, preset):
                yield dict(lane=lane, case=case, input_bytes=input_bytes, preset=preset, **row)


def fixed_key(row):
    return row["program"], row["profile"], row["output_format"], row["binary"]


def common_workloads(cohorts):
    by_lane = defaultdict(dict)
    excluded = defaultdict(set)
    for (lane, case, input_bytes), rows in cohorts:
        if (lane, case) in SCALE_SUBSETS:
            excluded[lane].add(case)
            continue
        by_lane[lane][case, input_bytes] = {fixed_key(row): row for row in rows}
    for lane, cases in sorted(by_lane.items()):
        if lane != FINALS and len(cases) < 2:
            continue
        profiles = []
        first, *others = cases.values()
        common = set(first).intersection(*others)
        all_keys = set().union(*cases.values())
        for key in first:
            if key not in common:
                continue
            fixed = [rows[key] for rows in cases.values()]
            base = fixed[0]
            eligible = base["eligible_program"]
            if any(row["eligible_program"] != eligible for row in fixed):
                eligible = None
            utilities = base["utilities"] if len(fixed) == 1 else {
                preset: geometric([row["utilities"][preset] / 100 for row in fixed], [1] * len(fixed))
                for preset in PRESETS
            }
            profiles.append({"program": base["program"], "eligible_program": eligible,
                             "profile": base["profile"],
                             "format": " / ".join(sorted({row["format"] for row in fixed})),
                             "utilities": utilities})
        repeated_names = Counter(case for case, _ in cases)
        labels = [case if repeated_names[case] == 1 else f"{case} ({size:,} bytes)"
                  for case, size in cases]
        yield {"lane": lane, "cases": labels, "profiles": profiles, "omitted": len(all_keys - common),
               "separate_scale": sorted(excluded[lane])}


def windows_top_programs(data, preset="Balanced", limit=5):
    """Return distinct, fixed-settings program leaders and their fixture coverage."""
    if preset not in PRESETS:
        raise ValueError(f"unknown scoring preset {preset!r}")
    finals = (entry for entry in scored_cohorts(data) if entry[0][0] == FINALS)
    suite = next(common_workloads(finals), None)
    if suite is None:
        return {"lane": FINALS, "fixtureCount": 0, "cases": [], "programs": []}
    return windows_programs_for_suite(suite, preset, limit)


def windows_programs_for_suite(suite, preset, limit):
    rows = program_scores(suite["profiles"], preset)
    return {"lane": FINALS, "fixtureCount": len(suite["cases"]), "cases": suite["cases"],
            "programs": [row for row in rows if row["position"] is not None][:limit]}


def write_csv(path, fields, rows):
    with path.open("w", newline="", encoding="utf-8") as sink:
        writer = csv.DictWriter(sink, fieldnames=fields, lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def esc(value):
    return html.escape(str(value), quote=True)


def points(value):
    if value is None:
        return "—"
    if value in (0, 100):
        return str(int(value))
    return f"{value:.1f}"


def board_markup(preset, contents):
    hidden = "" if preset == "Balanced" else " hidden"
    return f'<div class="board" data-preset="{esc(preset)}"{hidden}>{contents}</div>'


def ranking_table(rows, title):
    headers = ("Rank", "Program", "Fixed settings", "Format", "Score", "Utility")
    heading = "".join(f'<th scope="col">{name}</th>' for name in headers)
    body = []
    for row in rows:
        values = (row["position"] if row["position"] is not None else "Unranked", row["program"],
                  row["profile"], row["format"], points(row["score"]), f"{row['utility']:.2f}")
        body.append("<tr>" + "".join(f"<td>{esc(value)}</td>" for value in values) + "</tr>")
    return (f'<div class="scroll" tabindex="0" role="region" aria-label="{esc(title)}">'
            f'<table><thead><tr>{heading}</tr></thead>'
            f'<tbody>{"".join(body)}</tbody></table></div>')


def fixture_count(count):
    return f"{count} fixture" + ("" if count == 1 else "s")


def top_markup(suites):
    suite = next((suite for suite in suites if suite["lane"] == FINALS), None)
    count = fixture_count(len(suite["cases"]) if suite else 0)
    parts = [f'<h2 id="windows-leaders">Top five Windows programs</h2><p>{esc(FINALS)} · {count}</p>']
    if suite:
        parts.append(f'<p>Matched fixtures · {esc(", ".join(suite["cases"]))}</p>')
        for preset in PRESETS:
            ranking = windows_programs_for_suite(suite, preset, 5)["programs"]
            contents = ranking_table(ranking, f"Windows top programs, {preset}") if ranking else (
                "<p>A relative program ranking needs two distinct programs with a fixed setting "
                "that completed every listed fixture.</p>"
            )
            parts.append(board_markup(preset, contents))
    else:
        parts.append("<p>Windows program finals results are pending.</p>")
    return "".join(parts)


def suite_markup(suite):
    if not suite["profiles"]:
        return ""
    count = fixture_count(len(suite["cases"]))
    parts = [f'<article><h2>{esc(suite["lane"])}</h2><p>{count} · {len(suite["profiles"])} profiles '
             f'with full coverage · {suite["omitted"]} excluded for partial coverage</p>'
             f'<details><summary>Matched fixtures</summary><p>{esc(", ".join(suite["cases"]))}</p></details>']
    if suite["separate_scale"]:
        names = esc(", ".join(suite["separate_scale"]))
        parts.append(f'<p>Separate scale comparison for {names} used a smaller roster of settings. '
                     '<a href="benchmarks.html">View individual workloads</a></p>')
    for preset in PRESETS:
        contents = []
        leaders = program_scores(suite["profiles"], preset)
        if leaders:
            contents.append("<h3>Program rankings</h3>")
            contents.append(ranking_table(leaders, f'{suite["lane"]} programs, {preset}'))
        profiles = profile_scores(suite["profiles"], preset)
        if len(profiles) >= 2:
            contents.append(f"<details><summary>All {len(profiles)} ranked settings</summary>"
                            + ranking_table(profiles, f'{suite["lane"]} profiles, {preset}') + "</details>")
        parts.append(board_markup(preset, "".join(contents) or "<p>Two complete settings are needed for a rank.</p>"))
    return "".join(parts) + "</article>"


def export_scores(data, directory):
    rows = list(individual_scores(data))
    suites = list(common_workloads(scored_cohorts(data)))
    results = directory / "results"
    results.mkdir(exist_ok=True)
    write_csv(results / "scores.csv", PROFILE_FIELDS, rows)
    write_csv(results / "program-scores.csv", PROGRAM_FIELDS, per_case_program_scores(data))
    template = Path(__file__).with_name("scores.template.html").read_text(encoding="utf-8")
    page = template.replace("<!--WINDOWS-->", top_markup(suites))
    page = page.replace("<!--BOARDS-->", "".join(map(suite_markup, suites)))
    (directory / "scores.html").write_bytes(page.encode("utf-8"))
    return rows, suites

"""Build the offline leaderboard and the individual winners directly from the finals."""

from collections import defaultdict
from html import escape
from pathlib import Path

from score_profiles import windows_top_programs


WORKLOADS = {
    "ripgrep": "ripgrep source tree",
    "silesia-dickens": "Dickens text",
    "dwd-hamburg": "Hamburg weather records",
}
PREFERENCES = {
    "balanced": "Balanced",
    "fast": "Fast creation",
    "restore": "Frequent restore",
    "smallest": "Smallest",
}


def collect_finals(data):
    boards = {}
    workloads = []
    for key, preset in PREFERENCES.items():
        result = windows_top_programs(data, preset, limit=None)
        workloads = result["cases"]
        boards[key] = [dict(row, rank=row["score"]) for row in result["programs"]]
    return {"lane": "Windows program finals", "workloads": workloads, "presets": boards}


def display_program(program):
    return {"ZipWiz": "ZipWiz lab", "bsdtar": "Windows bsdtar"}.get(program, program)


def display_score(score):
    return f"{score:.1f}".removesuffix(".0")


def measured_winners(rows, metric):
    best = min(r[metric] for r in rows)
    winners = sorted({display_program(r["primaryProgram"]) for r in rows if r[metric] == best})
    names = " &amp; ".join(escape(name) for name in winners)
    value = f"{best:,} bytes" if metric == "bytes" else f"{best:,.1f} ms"
    return f"<td>{names}<small>{value}</small></td>"


def write_top_five(data, destination):
    finals = data["topFiveFinals"]
    board = finals["presets"]["balanced"]
    cases = finals["workloads"]
    names = ", ".join(WORKLOADS.get(case, case) for case in WORKLOADS if case in cases)
    leaderboard = "".join(
        f'<li><span class="place">{r["position"]}</span>'
        f'<strong>{escape(display_program(r["program"]))}</strong>'
        f'<span class="score">{display_score(r["score"])}<small> / 100</small></span></li>'
        for r in board[:5]
    )
    grouped = defaultdict(list)
    for row in data["rows"]:
        if row["lane"] == finals["lane"] and row.get("programLeaderboardEligible"):
            grouped[row["case"]].append(row)
    metrics = "".join(
        "<tr><th scope=\"row\">" + escape(WORKLOADS[case]) + "</th>"
        + "".join(measured_winners(grouped[case], metric) for metric in ("bytes", "enc", "dec"))
        + "</tr>" for case in WORKLOADS if case in grouped
    )
    message = (f"{len(board)} programs · {len(cases)} workloads · Windows" if board
               else "Waiting for comparable verified program results.")
    template = Path(__file__).with_name("top5.template.html").read_text(encoding="utf-8")
    for marker, value in {"<!--SCOPE-->": message, "<!--LEADERS-->": leaderboard,
                          "<!--METRICS-->": metrics, "<!--WORKLOADS-->": escape(names)}.items():
        template = template.replace(marker, value)
    destination.write_text(template, encoding="utf-8", newline="\n")

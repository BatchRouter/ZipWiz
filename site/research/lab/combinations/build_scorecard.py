"""Rebuild the offline browser scorecard from the recorded benchmark results."""

import argparse
import json
from pathlib import Path
import tempfile

from combinations_page import write_combinations
from scorecard_data import build_data
from score_profiles import export_scores
from software_page import write_software_page
from top_programs import collect_finals, write_top_five


def main():
    here = Path(__file__).resolve().parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--results", type=Path, default=here / "results")
    parser.add_argument("--out", type=Path, default=here / "benchmarks.html")
    args = parser.parse_args()
    template = (here / "scorecard.template.html").read_text(encoding="utf-8")
    marker = "__ZIPWIZ_DATA__"
    if template.count(marker) != 1:
        raise ValueError("the template must have exactly one JSON insertion point")
    data = build_data(args.results.resolve(strict=True))
    if not data["rows"] or not data["lanes"]:
        raise ValueError("benchmark results are empty")
    data["topFiveFinals"] = collect_finals(data)
    payload = json.dumps(data, ensure_ascii=False, allow_nan=False, separators=(",", ":"))
    payload = payload.replace("<", r"\u003c").replace(">", r"\u003e").replace("&", r"\u0026")
    catalog = json.loads((here / "software-catalog.json").read_text(encoding="utf-8-sig"))
    directory = args.out.resolve().parent
    with tempfile.TemporaryDirectory(dir=directory, prefix=".scorecard-build-") as work:
        staged = Path(work)
        export_scores(data, staged)
        write_top_five(data, staged / "top5.html")
        write_combinations(data, staged / "combinations.html")
        coverage = write_software_page(catalog, data, staged / "software.html")
        (staged / "explorer.html").write_bytes(template.replace(marker, payload).encode("utf-8"))
        (directory / "results").mkdir(exist_ok=True)
        for item in ("results/scores.csv", "results/program-scores.csv", "scores.html", "software.html",
                     "top5.html", "combinations.html"):
            (staged / item).replace(directory / item)
        (staged / "explorer.html").replace(args.out)
    print(f"{len(data['rows']):,} benchmark entries across {len(data['lanes'])} series: {args.out}")
    print(f"Priority programs measured: {coverage['priorityMeasured']} / {coverage['priorityTotal']}")


if __name__ == "__main__":
    main()

"""Render the lossless combination experiments from verified scorecard rows."""

from collections import defaultdict
from html import escape
from pathlib import Path
import math
import re


HEADER_STAGES = {
    "original": "Original file table",
    "stored-fixed": "Keep fixed-width fields and add a table wrapper",
    "stored-varints": "Encode lengths as variable-width integers",
    "stored-prefix": "Keep varints and share adjacent filename prefixes",
    "zstd3-fixed": "Compress the fixed-width table with Zstd-3",
    "zstd3-varints": "Compress the varint table with Zstd-3",
    "zstd3-prefix": "Prefix reuse, varints and Zstd-3",
}
HEADER_PAIRS = (
    ("original", "stored-fixed", "Add wrapper only"),
    ("stored-fixed", "stored-varints", "Replace fixed-width lengths with varints"),
    ("stored-varints", "stored-prefix", "Reuse the prefix of the preceding path"),
    ("stored-prefix", "zstd3-prefix", "Compress the prefix table with Zstd-3"),
    ("zstd3-fixed", "zstd3-prefix", "Add prefix reuse and varints with Zstd-3 held fixed"),
)
DENSITY_LANES = {
    "Artifact density challenge": (
        "density-challenge.md",
        "Whole file trees. Change file ordering, exact duplicate references, or codec settings inside a self-contained prototype.",
        ("density-",),
    ),
    "Typed numeric density": (
        "typed-density.md",
        "Whole binary inputs with four known interleaved 32-bit fields. The typed layout separates byte lanes and codes byte differences before Zstd.",
        ("typed-",),
    ),
    "Text density pilot": (
        "text-density.md",
        "Lossless text layout followed by the same 7-Zip PPMd backend. The enwik8 prefix and complete Dickens corpus are separate inputs.",
        (),
    ),
    "Integer density pilot": (
        "integer-density.md",
        "Predictor, integer representation, and codec experiments on exact integer inputs. Encoded sizes include reconstruction metadata and framing.",
        (),
    ),
}
ARTIFACT_PAIRS = (
    ("density-path-xz9-plain", "density-type-xz9-plain", "Sort by type with XZ-9 and plain storage fixed"),
    ("density-type-xz9-plain", "density-type-xz9-dedup", "Add exact duplicate references to type-ordered XZ-9"),
    ("density-type-xz9-dedup", "density-history-xz9-dedup", "Use release history ordering instead of type ordering"),
    ("density-type-xz9-dedup", "density-type-xz9e-dedup", "Use XZ-9 extreme with type and references fixed"),
    ("density-type-xz9e-dedup", "density-type-xz9e-pb0-dedup", "Set position bits to zero with XZ-9 extreme fixed"),
    ("density-path-zstd22-dedup", "density-type-zstd22-dedup", "Sort by type with Zstd-22 and references fixed"),
    ("density-type-zstd22-dedup", "density-history-zstd22-dedup", "Use release history ordering with Zstd-22 and references fixed"),
)
TYPED_PAIRS = tuple(
    (f"plain-zstd{level}", f"typed-split-bytedelta-zstd{level}",
     f"Separate byte lanes, code byte differences and compress lanes independently at Zstd-{level}")
    for level in (3, 8, 16)
)
PROBE_PAIRS = (
    ("plain-joint-zstd3-raw", "transpose16-joint-zstd3-raw", "Transpose bytes out of interleaved records"),
    ("transpose16-joint-zstd3-raw", "transpose16-split-zstd3-raw", "Split the transposed lanes without byte delta"),
    ("transpose16-joint-zstd3-raw", "transpose16-bytedelta-joint-zstd3-raw", "Add byte delta and keep joint compression"),
    ("transpose16-bytedelta-joint-zstd3-raw", "transpose16-bytedelta-split-zstd3-raw", "Split the byte-delta lanes"),
)


def file_link(source, label):
    if not isinstance(source, str) or not re.fullmatch(r"[\w.-]+(?:/[\w.-]+)*(?:#[\w.%-]+)?", source):
        return ""
    return f'<a href="{escape(source, quote=True)}">{escape(label)}</a>'


def byte_count(value):
    return f"{value:,} B"


def time_value(value):
    if not isinstance(value, (int, float)) or not math.isfinite(value):
        return "—"
    return f"{value:,.6f}".rstrip("0").rstrip(".")


def byte_change(base, result):
    difference = result["bytes"] - base["bytes"]
    if not difference:
        return '<span class="delta">Same size</span>'
    percent = 100 * abs(difference) / base["bytes"]
    direction, style = ("smaller", "gain") if difference < 0 else ("larger", "loss")
    return f'<span class="delta {style}">{byte_count(abs(difference))} {direction} ({percent:.2f}%)</span>'


def table(title, headers, body):
    head = "".join(f'<th scope="col"{decor}>{text}</th>' for text, decor in headers)
    return (
        f'<div class="scroll" role="region" aria-label="{escape(title, quote=True)}" tabindex="0">'
        f'<table><caption>{escape(title)}</caption><thead><tr>{head}</tr></thead>'
        f'<tbody>{"".join(body)}</tbody></table></div>'
    )


NUMERIC = ' class="num"'
RESULT_HEADERS = (
    ("Profile", ""), ("Complete bytes", NUMERIC), ("% of input", NUMERIC),
    ("Create ms", NUMERIC), ("Restore ms", NUMERIC), ("Timed n", NUMERIC), ("Receipt", ""),
)


def result_table(title, rows, method_label=lambda row: row["method"]):
    listed = []
    for row in rows:
        source = file_link(row.get("source"), f'Data for {row["method"]}') or "—"
        family = f'{row["family"]} · {row["format"]}'
        ratio = row["bytes"] * 100 / row["input"]
        listed.append(
            f'<tr><th scope="row" class="identifier">{escape(method_label(row))}'
            f'<small>{escape(family)}</small></th>'
            f'<td class="num">{byte_count(row["bytes"])}</td><td class="num">{ratio:.2f}%</td>'
            f'<td class="num">{time_value(row.get("enc"))}</td><td class="num">{time_value(row.get("dec"))}</td>'
            f'<td class="num">{row["n"] or "—"}</td><td>{source}</td></tr>'
        )
    return table(title, RESULT_HEADERS, listed)


def ablation_table(title, rows, pairs, timing=True):
    entries = []
    for first, second, change in pairs:
        before, after = rows.get(first), rows.get(second)
        if before is None or after is None:
            continue
        time_cells = "".join(
            f'<td class="num">{time_value(before.get(key))} → {time_value(after.get(key))}</td>'
            for key in ("enc", "dec")
        ) if timing else ""
        entries.append(
            f'<tr><th scope="row" class="step">{escape(change)}'
            f'<small>{escape(before["method"])} → {escape(after["method"])}</small></th>'
            f'<td class="num">{byte_count(before["bytes"])}</td><td class="num">{byte_count(after["bytes"])}</td>'
            f'<td>{byte_change(before, after)}</td>{time_cells}</tr>'
        )
    if not entries:
        return ""
    headers = [("What changed", ""), ("Before", NUMERIC), ("After", NUMERIC), ("Effect on size", "")]
    if timing:
        headers.extend([("Create ms", NUMERIC), ("Restore ms", NUMERIC)])
    return table(title, headers, entries)


def measured_scope(case, input_bytes, rows):
    repetitions = sorted({row["n"] for row in rows if row["n"]})
    repeat_label = ", ".join(map(str, repetitions))
    run_text = f" · Measured repeats per profile {repeat_label}" if repeat_label else " · Size only"
    return f'<p class="meta">{escape(case)} · {byte_count(input_bytes)} input{run_text}</p>'


def best_size(rows):
    return min(rows, key=lambda row: (row["bytes"], row["method"]), default=None)


def by_workload(rows):
    groups = defaultdict(list)
    for row in rows:
        groups[(row["case"], row["input"])].append(row)
    return sorted(groups.items())


def size_card(name, value, note):
    return f'<div class="call"><dt>{escape(name)}</dt><dd>{value}<small>{escape(note)}</small></dd></div>'


def is_seven_zip(row):
    return "7-Zip" in row.get("programs", ()) or row.get("primaryProgram") == "7-Zip" or row["family"] == "7-Zip"

def metadata_section(rows):
    header = [row for row in rows if row["lane"] == "Header size probe" and row["case"] == "tiny-structured"]
    if not header:
        return '<p class="note">Verified metadata results are not available in this build.</p>'
    input_bytes = header[0]["input"]
    header = [row for row in header if row["input"] == input_bytes]
    stages = {row["method"].rsplit(" / ", 1)[-1]: row for row in header}
    baseline, combined = stages.get("original"), stages.get("zstd3-prefix")
    parts = ['<article class="card"><h3>Many small files with related names</h3>',
             measured_scope("tiny-structured", input_bytes, header),
             '<p>The probe replaces the file table. The original compressed data and payload integrity records '
             'stay byte-identical. Sizes include the revised table, its wrapper and the original payload.</p>']
    if baseline and combined:
        parts.append('<dl class="calls">' +
                     size_card("Original table", byte_count(baseline["bytes"]), "Whole archive") +
                     size_card("Prefix reuse + varints + Zstd-3", byte_count(combined["bytes"]), "Whole experimental archive") +
                     size_card("Effect of the complete change", byte_change(baseline, combined), "Compared with the original archive") +
                     '</dl>')
    parts.append(ablation_table("Matched file-table changes", stages, HEADER_PAIRS, timing=False))
    stock = [row for row in rows if row["lane"] == "Stock disk comparison" and
             row["case"] == "tiny-structured" and row["input"] == input_bytes]
    seven = best_size(row for row in stock if is_seven_zip(row))
    tar_zstd = best_size(row for row in stock if row["format"] == "tar.zst")
    peers = [row for row in (combined, seven, tar_zstd) if row]
    if len(peers) > 1:
        parts.extend([
            '<h4>Whole archive sizes on the same input</h4>',
            '<p class="note">The wrapper probe has no creation or restore measurement. '
            'The tools record archive metadata differently.</p>',
            result_table("Same-input size comparison with measured stock profiles", peers,
                         lambda row: HEADER_STAGES["zstd3-prefix"] if row is combined else row["method"]),
        ])
        if combined and seven:
            parts.append(f'<p>Against the smallest tested 7-Zip setting on this input, '
                         f'the combined table produced an output {byte_change(seven, combined)}.</p>'
                         if combined["bytes"] != seven["bytes"] else
                         '<p>The combined table matched the smallest tested 7-Zip size on this input.</p>')
    parts.extend([
        f'<details><summary>All {len(header)} verified file-table profiles</summary>',
        result_table("Tiny-file metadata experiment", sorted(header, key=lambda row: row["bytes"]),
                     lambda row: HEADER_STAGES.get(row["method"].rsplit(" / ", 1)[-1], row["method"])),
        '</details>',
        f'<p class="meta">{file_link("header_probe.py", "Probe implementation")} · '
        f'{file_link("results/header-probe.csv", "Raw verification receipt")}</p></article>',
    ])
    return "".join(parts)


TEXT_PAIRS = (
    ("7z-ppmd-text-mem128m-order12", "text-case-ppmd-mem128m-order12",
     "Split case flags from the text, keeping the PPMd preset fixed"),
    ("7z-ppmd-text-mem128m-order12", "text-words2048-ppmd-mem128m-order12",
     "Add a 2,048-token dictionary and separate case flags at the same PPMd preset"),
    ("text-case-ppmd-mem128m-order12", "text-words2048-ppmd-mem128m-order12",
     "Add word tokens to the case-split layout"),
)
INTEGER_PAIRS = (
    ("plain-zstd16", "delta-varint-zstd16", "Add integer delta and varints with Zstd-16 held fixed"),
    ("delta-bitpack128-zstd16", "delta-patched128-zstd16", "Encode outliers separately within 128-integer blocks"),
    ("delta-patched128-zstd16", "delta2-patched128-zstd16", "Change predictor order with patched packing held fixed"),
)
DENSITY_PAIRS = {
    "Artifact density challenge": ARTIFACT_PAIRS,
    "Typed numeric density": TYPED_PAIRS,
    "Text density pilot": TEXT_PAIRS,
    "Integer density pilot": INTEGER_PAIRS,
}


def is_combination(lane, row):
    method = row["method"]
    if lane == "Text density pilot":
        return method.startswith("text-") or row["family"] == "ZipWiz text layout + 7-Zip"
    if lane == "Integer density pilot":
        return method.startswith(("delta-", "delta2-"))
    return method.startswith(DENSITY_LANES[lane][2])


def render_density_case(lane, case, input_bytes, rows):
    methods = {row["method"]: row for row in rows}
    combined = best_size(row for row in rows if is_combination(lane, row))
    seven = best_size(row for row in rows if is_seven_zip(row) and not is_combination(lane, row))
    blosc = best_size(row for row in rows if row["method"].startswith("blosc2-"))
    parts = [f'<article class="card"><h3>{escape(case)}</h3>',
             measured_scope(case, input_bytes, rows)]
    peer = seven or blosc
    if combined and peer:
        peer_label = "7-Zip" if seven else "Blosc2"
        parts.extend([
            f'<h4>Smallest combined prototype and smallest tested {peer_label} profile</h4>',
            result_table("Same measurement lane, same input", [combined, peer]),
            f'<p>Combined output versus {peer_label} <strong>{byte_change(peer, combined)}</strong>.</p>',
        ])
    ordered = DENSITY_PAIRS[lane]
    parts.append(ablation_table("Matched stages on this input", methods, ordered))
    summary = f'All {len(rows)} completed profiles for {case}'
    parts.extend([
        f'<details{" open" if len(rows) <= 7 else ""}><summary>{escape(summary)}</summary>',
        result_table(summary, sorted(rows, key=lambda row: (row["bytes"], row["method"]))),
        '</details></article>',
    ])
    return "".join(parts)


def issues_section(issues):
    entries = []
    for issue in issues:
        reasons = " · ".join(issue.get("reasons", ()))
        label = f'{issue["case"]} · {issue["method"]} · {issue["successful"]}/{issue["attempted"]} measured restores'
        source = file_link(issue.get("source"), "Raw attempts")
        entries.append(f'<li>{escape(label)}<small class="note"> {escape(reasons)}'
                       f'{" · " + source if source else ""}</small></li>')
    if not entries:
        return ""
    return (f'<details><summary>{len(entries)} incomplete profiles and timeouts</summary>'
            f'<ul class="issue-list">{"".join(entries)}</ul></details>')


def density_section(rows, lanes):
    parts = []
    for lane, (source, scope, _) in DENSITY_LANES.items():
        subset = [row for row in rows if row["lane"] == lane]
        metadata = lanes.get(lane, {})
        issues = metadata.get("issues", ())
        if not subset and not issues:
            continue
        parts.extend([
            f'<section><h3>{escape(lane)}</h3><p>{escape(scope)}</p>',
            f'<p class="meta">{file_link(source, "Methodology and reproducibility")}</p>',
        ])
        note = metadata.get("note")
        if note:
            parts.append(f'<p class="note">{escape(note)}</p>')
        for (case, input_bytes), group in by_workload(subset):
            parts.append(render_density_case(lane, case, input_bytes, group))
        parts.append(issues_section(issues))
        parts.append('</section>')
    if not parts:
        return '<p class="note">Complete density trials will appear here after their verified receipts are included.</p>'
    return '<p>Creation and restore are measured wall-clock medians within each lane. Keep timing comparisons within a lane and workload.</p>' + "".join(parts)


def numeric_probe(rows):
    subset = [row for row in rows if row["lane"] == "Rust lane probe" and row["case"] == "dwd-hamburg"]
    if not subset:
        return ""
    input_bytes = subset[0]["input"]
    subgroup = {row["method"]: row for row in subset if row["input"] == input_bytes}
    comparison = ablation_table("Different layouts with Zstd-3 held fixed", subgroup, PROBE_PAIRS)
    if not comparison:
        return ""
    return (
        '<section aria-labelledby="raw-probe"><h2 id="raw-probe">Why numeric layout can matter</h2>'
        '<article class="card"><h3>Raw in-memory probe on Hamburg weather records</h3>'
        + measured_scope("dwd-hamburg", input_bytes, subgroup.values()) +
        '<p>The output is a standalone numeric frame with its digests. It carries no file paths. '
        'These in-memory timings describe the layout probe, separate from disk archive workflows.</p>'
        + comparison +
        f'<p class="meta">{file_link("results/lane-probe.csv", "Raw timing and verification receipt")}</p>'
        '</article></section>'
    )


def write_combinations(data, destination):
    """Write the self-contained HTML page beside the scorecard and its receipts."""
    template = Path(__file__).with_name("combinations.template.html")
    document = template.read_text(encoding="utf-8")
    rows = data["rows"]
    sections = {
        "<!--METADATA-->": metadata_section(rows),
        "<!--DENSITY-->": density_section(rows, data["lanes"]),
        "<!--PROBE-->": numeric_probe(rows),
    }
    for marker, section in sections.items():
        if document.count(marker) != 1:
            raise ValueError(f"expected exactly one combinations page marker {marker}")
        document = document.replace(marker, section)
    Path(destination).write_text(document, encoding="utf-8", newline="\n")

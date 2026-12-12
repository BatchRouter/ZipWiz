"""Render the published software inventory beside the offline scorecard."""

from collections import defaultdict
from html import escape
from pathlib import Path
import re
from urllib.parse import quote, urlsplit


SOURCE_NAMES = {
    "debian": "Debian Popularity Contest",
    "homebrewFormula": "Homebrew formulae",
    "homebrewCask": "Homebrew casks",
}
ROLE_NAMES = {
    "archive": "Archiver", "frontend": "Archive interface", "fork": "Separate distribution",
    "stream": "Stream compressor", "decoder": "Reader", "domain": "Schema-aware compressor",
    "image": "Image or filesystem tool", "backup": "Backup tool",
}
REASON_NAMES = {
    "bundled": "Bundled workflow", "desktop": "Desktop workflow",
    "format-owner": "Format owner", "interop": "Interoperability",
}
STATUS_NAMES = {
    "direct": "Direct round trips", "extract": "Extraction-only results",
    "shell": "Shell engine measured", "probe": "Library probe", "unmeasured": "Unmeasured",
}
STATUS_COUNTS = {"direct": "roundTrip", "extract": "extractionOnly", "shell": "shellEngine",
                 "probe": "libraryProbe", "unmeasured": "unmeasured"}
DIRECT_CONTEXT = {
    "winrar": "The benchmark covers the RAR command-line executable. WinRAR’s desktop workflow remains unmeasured.",
    "7zip": "The benchmark uses 7-Zip command-line executables. The desktop workflow remains unmeasured.",
    "libarchive": "Recorded bsdtar workflows cover the tested filters and their named helpers.",
    "gnu-tar": "Recorded GNU tar workflows include the named compressor for each filtered TAR.",
    "info-zip": "The tested workflow uses the Info-ZIP zip and unzip executables.",
    "peazip": "The benchmark covers the native PEA command-line workflow from the PeaZip distribution. The desktop workflow remains unmeasured.",
    "bandizip": "The benchmark covers the Bandizip command-line executable.",
    "nanazip": "The benchmark covers NanaZip’s command-line archive workflows.",
    "powershell-archive": "The benchmark covers Compress-Archive and Expand-Archive from Microsoft.PowerShell.Archive.",
}
PROBES = (
    ("Blosc2", "Blosc2 chunk probe", "Blosc2",
     "Python-Blosc2 called the native chunk encoder and decoder in memory."),
    ("libzstd", "Zstd layout pilot", "libzstd",
     "The layout pilot measured libzstd frame sizes through the library API."),
)


def _key(value: str) -> str:
    return value.strip().casefold()


def _aliases(program: dict) -> set[str]:
    # Benchmark aliases identify implementations. General aliases also include
    # commands such as tar that multiple products can provide.
    return {_key(alias) for alias in (program["id"], program["name"], *program.get("benchmarkAliases", []))}


def _coverage(catalog: dict, scorecard: dict) -> tuple[dict, list, dict]:
    programs = catalog["programs"]
    if len({program["id"] for program in programs}) != len(programs):
        raise ValueError("software catalog program IDs must be unique")
    claims = defaultdict(set)
    surface_claims = defaultdict(set)
    for program in programs:
        for alias in _aliases(program):
            claims[alias].add(program["id"])
        for surface in program.get("benchmarkSurfaces", []):
            surface_claims[_key(surface)].add(program["id"])
    by_label = defaultdict(list)
    by_surface = defaultdict(list)
    verified_rows = [row for row in scorecard["rows"] if row.get("verified", True) is True]
    for row in verified_rows:
        restored = row.get("dec") is not None
        round_trip = restored and row.get("enc") is not None
        if round_trip or (restored and row.get("scope") == "extract-only"):
            for name in set(row.get("programs", [])):
                by_label[_key(name)].append(row)
        if round_trip and row.get("coverageKind") == "shell-engine":
            for name in set(row.get("coverageSurfaces", [])):
                by_surface[_key(name)].append(row)
    links = defaultdict(list)
    for name in scorecard.get("externalPrograms", []):
        key = _key(name)
        if by_label[key] and len(claims[key]) == 1:
            program_id, = claims[key]
            links[program_id].append((name, by_label[key]))
    surface_links = defaultdict(list)
    for name in scorecard.get("coverageSurfaces", []):
        key = _key(name)
        if by_surface[key] and len(surface_claims[key]) == 1:
            program_id, = surface_claims[key]
            surface_links[program_id].append((name, by_surface[key]))

    probes = []
    probes_for_product = defaultdict(list)
    for label, lane, family, description in PROBES:
        rows = [row for row in verified_rows if row["lane"] == lane and row["family"] == family]
        if not rows:
            continue
        probe = {"name": label, "description": description, "rows": len(rows)}
        probes.append(probe)
        if len(claims[_key(label)]) == 1:
            program_id, = claims[_key(label)]
            probes_for_product[program_id].append(probe)

    coverage = {}
    counts = {
        "total": len(programs), "priorityTotal": 0, "measured": 0, "priorityMeasured": 0,
        "roundTrip": 0, "priorityRoundTrip": 0, "extractionOnly": 0, "priorityExtractionOnly": 0,
        "shellEngine": 0, "priorityShellEngine": 0,
        "libraryProbe": 0, "priorityLibraryProbe": 0, "unmeasured": 0, "priorityUnmeasured": 0,
    }
    for program in programs:
        program_id = program["id"]
        matches = links[program_id]
        surfaces = surface_links[program_id]
        product_probes = probes_for_product[program_id]
        if matches:
            round_trip = any(row.get("scope") != "extract-only" for _, rows in matches for row in rows)
            status = "direct" if round_trip else "extract"
        elif surfaces:
            status = "shell"
        elif product_probes:
            status = "probe"
        else:
            status = "unmeasured"
        coverage[program_id] = (status, matches, surfaces, product_probes)
        count_key = STATUS_COUNTS[status]
        counts[count_key] += 1
        if program["priority"]:
            counts["priorityTotal"] += 1
            counts["priority" + count_key[0].upper() + count_key[1:]] += 1
    counts["measured"] = counts["roundTrip"] + counts["extractionOnly"]
    counts["priorityMeasured"] = counts["priorityRoundTrip"] + counts["priorityExtractionOnly"]
    return coverage, probes, counts


def coverage_counts(catalog: dict, scorecard: dict) -> dict:
    """Count each catalog program once, using its declared priority membership."""
    return _coverage(catalog, scorecard)[2]


def _safe(value) -> str:
    return escape(str(value), quote=True)


def _url_link(url: str, label: str) -> str:
    address = urlsplit(url)
    if address.scheme not in {"https", "http"} or not address.hostname or address.username:
        return ""
    return f'<a href="{_safe(url)}">{_safe(label)}</a>'


def _benchmark_link(name: str, label: str, kind: str = "program") -> str:
    href = f"benchmarks.html#{kind}={quote(name, safe='')}"
    return f'<a class="measurement-link" href="{_safe(href)}">{_safe(label)}</a>'


def _evidence(program: dict) -> str:
    sources = program.get("evidence", {})
    groups = []
    for key, title in SOURCE_NAMES.items():
        items = []
        for row in sources.get(key, []):
            if key == "debian":
                metric = f"{row['installations']:,} reporting systems · package rank {row['packageRank']:,}"
            else:
                metric = f"{row['events']:,} events"
            items.append(f"<li><code>{_safe(row['key'])}</code> · {_safe(metric)}</li>")
        if items:
            groups.append(f"<div><dt>{_safe(title)}</dt><dd><ul>{''.join(items)}</ul></dd></div>")
    return '<dl class="evidence">' + "".join(groups) + "</dl>" if groups else ""


def _app_details(program: dict) -> str:
    evidence = _evidence(program)
    notes = program.get("notes")
    note = f"<p>{_safe(notes)}</p>" if notes else ""
    aliases = ", ".join(program.get("aliases", []))
    alias_text = f"<p><strong>Also listed as</strong> {_safe(aliases)}</p>" if aliases else ""
    backend = program.get("backend")
    backend_text = f"<p><strong>Backend</strong> {_safe(backend)}</p>" if backend else ""
    if not (evidence or note or alias_text or backend_text):
        return ""
    return (
        '<details class="program-details"><summary>Details and package evidence</summary>'
        f"{note}{backend_text}{alias_text}{evidence}</details>"
    )


def _card(program: dict, coverage: tuple, group_name: str) -> str:
    status, matches, surfaces, probes = coverage
    name = program["name"]
    program_id = program["id"]
    role = ROLE_NAMES.get(program["role"], program["role"])
    platform = " · ".join(program.get("platforms", []))
    formats = " · ".join(program.get("formats", []))
    distribution = program.get("distribution", "")
    reason = REASON_NAMES.get(program["priorityReason"], program["priorityReason"])
    priority = (f'<span class="priority" title="{_safe(reason)}">Priority</span>'
                if program["priority"] else "")
    context = DIRECT_CONTEXT.get(program_id, "") if status == "direct" else ""
    if status == "extract":
        context = "Benchmarked verified extraction from prebuilt archives. Archive sizes describe the supplied files."
        if program_id == "the-unarchiver":
            context = "Benchmarked the unar command-line extractor on prebuilt archives. The macOS application is a separate workflow."
    if status == "unmeasured":
        context = program.get("benchmarkNote") or program.get("measurementConstraint") or ""
        if program_id == "explorer":
            context = "No verified result for the Windows compressed-folder shell is in this snapshot."
    cover = f'<p class="coverage-note">{_safe(context)}</p>' if context else ""
    benchmark_links = []
    unique_tests = {id(row): row for _, rows in (*matches, *surfaces) for row in rows}
    if unique_tests:
        series = {row["lane"] for row in unique_tests.values()}
        result_word = "result" if len(unique_tests) == 1 else "results"
        info = f"{len(unique_tests):,} benchmark {result_word} across {len(series):,} series"
        cover += f'<p class="result-meta">{_safe(info)}</p>'
        for linked_name, _ in matches:
            label = "View benchmark results" if len(matches) == 1 else f"Results for {linked_name}"
            if status == "extract" and len(matches) == 1:
                label = "View extraction results"
            benchmark_links.append(_benchmark_link(linked_name, label))
    for surface_name, rows in surfaces:
        detail = next((row["coverageDetail"] for row in rows if row.get("coverageDetail")), "")
        if detail:
            cover += f'<p class="coverage-note">{_safe(detail)}. Covers scripted ZIP creation and extraction. Interactive File Explorer remains unmeasured.</p>'
        benchmark_links.append(_benchmark_link(surface_name, "View shell engine results", kind="surface"))
    if probes:
        for probe in probes:
            cover += f'<p class="coverage-note">{_safe(probe["description"])}</p>'
            benchmark_links.append(_benchmark_link(probe["name"], "View library probe"))

    official = [
        _url_link(url, "Publisher source" if len(program["officialSources"]) == 1 else f"Publisher source {index}")
        for index, url in enumerate(program["officialSources"], 1)
    ]
    link_items = "".join(f"<li>{link}</li>" for link in (*benchmark_links, *official) if link)
    links = f'<ul class="card-links">{link_items}</ul>' if link_items else ""
    search = " ".join(
        str(value) for value in (name, program_id, role, group_name, platform, formats, distribution,
                                 program.get("backend", ""), *program.get("aliases", []),
                                 *program.get("benchmarkAliases", [])) if value
    )
    return f"""
    <article class="card" data-program="{_safe(program_id)}" data-priority="{int(program['priority'])}"
      data-coverage="{status}" data-search="{_safe(search)}" aria-labelledby="software-{_safe(program_id)}">
      <div class="card-head">
        <h3 id="software-{_safe(program_id)}">{_safe(name)}</h3>
        <div class="badges"><span class="status {status}">{STATUS_NAMES[status]}</span>{priority}</div>
      </div>
      <p class="descriptor">{_safe(' · '.join(part for part in (role, platform) if part))}</p>
      {f'<p class="formats"><strong>Formats</strong> {_safe(formats)}</p>' if formats else ''}
      {f'<p class="distribution">{_safe(distribution)}</p>' if distribution else ''}
      {cover}
      {links}
      {_app_details(program)}
    </article>
    """


def _source_items(sources: dict) -> str:
    items = []
    for key, source in sources.items():
        title = SOURCE_NAMES.get(key, key)
        data = _url_link(source.get("source", ""), "Data snapshot")
        method = _url_link(source.get("information", ""), "Source methodology")
        period = (f"{source['startDate']} to {source['endDate']}"
                  if source.get("startDate") and source.get("endDate") else source.get("period", ""))
        detail = " · ".join(part for part in (source.get("unit", ""), period) if part)
        items.append(f"<li><strong>{_safe(title)}</strong><p>{_safe(detail)}</p>"
                     f'<div class="source-links">{data}{method}</div></li>')
    return "".join(items)


def _probe_items(probes: list) -> str:
    items = []
    for probe in probes:
        label = f"{probe['name']} · {probe['rows']:,} results"
        items.append(f"<li>{_benchmark_link(probe['name'], label)}<p>{_safe(probe['description'])}</p></li>")
    return "".join(items)


def _coverage_note(counts: dict, *, priority: bool = False) -> str:
    def count(name):
        return counts["priority" + name[0].upper() + name[1:]] if priority else counts[name]

    parts = [f"{count('extractionOnly'):,} extraction-only"] if count("extractionOnly") else []
    if count("shellEngine"):
        parts.append(f"{count('shellEngine'):,} shell-engine")
    if count("libraryProbe"):
        parts.append(f"{count('libraryProbe'):,} library-only")
    parts.append(f"{count('unmeasured'):,} unmeasured")
    return " · ".join(parts)


def write_software_page(catalog: dict, scorecard: dict, out: Path) -> dict:
    """Write a self-contained, file://-friendly page and return its coverage counts."""
    coverage, probes, counts = _coverage(catalog, scorecard)
    groups = {group["id"]: group["name"] for group in catalog["groups"]}
    grouped = defaultdict(list)
    for program in catalog["programs"]:
        group_id = program["group"]
        grouped[group_id].append(_card(program, coverage[program["id"]], groups[group_id]))
    sections = []
    options = []
    for group_id, name in groups.items():
        if not grouped[group_id]:
            continue
        options.append(f'<option value="{_safe(group_id)}">{_safe(name)}</option>')
        sections.append(f'<section class="software-group" data-group="{_safe(group_id)}"'
                        f' aria-labelledby="group-{_safe(group_id)}"><h2 id="group-{_safe(group_id)}">'
                        f'{_safe(name)}</h2><div class="card-grid">{"".join(grouped[group_id])}</div></section>')
    template = Path(__file__).with_name("software.template.html").read_text(encoding="utf-8")
    probe_markup = (_probe_items(probes) if probes else "<li>No library probe results are in this snapshot.</li>")
    coverage_options = "".join(f'<option value="{status}">{STATUS_NAMES[status]}</option>'
                               for status, key in STATUS_COUNTS.items() if counts[key])
    if counts["total"] > counts["unmeasured"]:
        coverage_options = '<option value="measured">Any measured evidence</option>' + coverage_options
    markers = {
        "__DATE__": _safe(catalog["snapshotDate"]), "__SECTIONS__": "".join(sections),
        "__GROUP_OPTIONS__": "".join(options), "__PROBES__": probe_markup,
        "__SOURCES__": _source_items(catalog["sources"]),
        "__COVERAGE_OPTIONS__": coverage_options,
        "__PRIORITYCOVERAGENOTE__": _coverage_note(counts, priority=True),
        "__COVERAGENOTE__": _coverage_note(counts),
        **{f"__{name.upper()}__": f"{number:,}" for name, number in counts.items()},
    }
    # One pass avoids interpreting marker-like strings in catalog data.
    pattern = re.compile("|".join(map(re.escape, markers)))
    content = pattern.sub(lambda match: markers[match.group()], template)
    content = "\n".join(line.rstrip() for line in content.splitlines()) + "\n"
    Path(out).write_text(content, encoding="utf-8", newline="\n")
    return counts

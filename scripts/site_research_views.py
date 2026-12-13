"""Build the branded site links around the unchanged lab dashboard receipts."""

from pathlib import Path
import re


LAB_VIEWS = {
    "benchmarks.html": "Explorer",
    "top5.html": "Top 5",
    "combinations.html": "Layouts",
    "scores.html": "Scores",
    "software.html": "Software",
}


def snapshot_path(name: str) -> str:
    return f"snapshot-pages/{name}.txt"


def preserve_presentation(content: str, previous: Path) -> str:
    """Keep the generated site shell and SEO metadata when refreshing data."""
    if not previous.is_file():
        return content

    existing = previous.read_text(encoding="utf-8")
    if "<!-- wiz:header -->" not in existing:
        return content

    for pattern in (
        r"<head>.*?</head>",
        r"<!-- wiz:header -->.*?<!-- /wiz:header -->",
        r"<!-- wiz:footer -->.*?<!-- /wiz:footer -->",
    ):
        region = re.search(pattern, existing, re.S)
        if not region:
            raise ValueError(f"Missing site presentation region in {previous}")
        content, count = re.subn(pattern, lambda _: region[0], content, count=1, flags=re.S)
        if count != 1:
            raise ValueError(f"Missing site presentation slot in {previous}")
    return content


def render_lab_view(name: str, snapshot: str, previous: Path) -> str:
    links = ['<a href="../../">Research overview</a>']
    for page, label in LAB_VIEWS.items():
        current = ' aria-current="page"' if page == name else ""
        links.append(f'<a href="{page}"{current}>{label}</a>')

    archive_navigation = f"""
  <!-- wiz:header -->
  <a class="zipwiz-archive-skip" href="#main">Skip to content</a>
  <!-- /wiz:header -->
  <div class="zipwiz-archive-context">
    <nav aria-label="CoreWiz lab pages">{''.join(links)}</nav>
    <p>CoreWiz lab · Experimental encoders and stock tools · <a href="../../release/">ZipWiz 0.1.0 results</a> ·
      <a href="../{snapshot_path(name)}" download>Original HTML</a></p>
  </div>
"""
    content, count = re.subn(
        r'<body><aside aria-label="Research snapshot".*?</aside>\s*(?:<a class="skip".*?</a>\s*)?',
        lambda _: f'<body class="zipwiz-archive-page">{archive_navigation}',
        snapshot,
        count=1,
        flags=re.S,
    )
    if count != 1 or content.count("<main>") != 1 or content.count("</body>") != 1:
        raise ValueError(f"Unexpected layout in the pinned snapshot for {name}")

    content = content.replace("<main>", '<main id="main" tabindex="-1">', 1)
    content = content.replace(
        "</head>", '<link rel="stylesheet" href="../../../assets/research-archive.css">\n</head>', 1,
    )
    if name == "benchmarks.html":
        content = content.replace("<h1>Compression results</h1>", "<h1>Compression benchmark explorer</h1>", 1)
        content = content.replace('      <p class="eyebrow">ZipWiz research</p>\n', "", 1)
        content = content.replace(
            '<section aria-label="Comparison controls">',
            '<section id="programs" aria-label="Comparison controls">', 1,
        )
        content = content.replace(
            'See how ZipWiz compares with the programs measured on each workload.',
            'Compare experimental ZipWiz archive layouts and stock tools on the same input.', 1,
        )
    body, end = content.split("</body>", 1)
    content = body.rstrip() + "\n  <!-- wiz:footer -->\n  <!-- /wiz:footer -->\n</body>" + end
    return preserve_presentation(content, previous)

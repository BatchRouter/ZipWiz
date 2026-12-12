"""Draw the complete-archive size chart from measured screen medians."""

import csv
from collections import defaultdict
from pathlib import Path

import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt
from matplotlib.ticker import PercentFormatter


root = Path(__file__).resolve().parent / "results"
rows = defaultdict(dict)
points = defaultdict(list)
with (root / "screen-summary.csv").open(newline="") as src:
    for row in csv.DictReader(src):
        rows[row["case"]][row["config"]] = int(row["archive_bytes"])
        points[row["case"]].append(row)

labels = {
    "numeric": "Interleaved telemetry (generated)",
    "versions": "Versioned files (generated)",
    "silesia-sao": "SAO star catalog",
    "silesia-samba": "Samba tar",
    "silesia-dickens": "Dickens text",
    "ripgrep": "ripgrep source tree",
    "tiny-structured": "Tiny structured files (generated)",
    "high-entropy": "Opaque mix (generated)",
}
fig, ax = plt.subplots(figsize=(10.0, 5.0), layout="constrained")
for i, case in enumerate(labels):
    sizes = rows[case]
    control = sizes["path-solid-zstd3"]
    best = min(sizes.values()) / control
    auto = sizes["auto-sampled-v1"] / control
    ax.plot([best, auto], [i, i], color="#acb7bd", linewidth=1.6, zorder=1)
    ax.scatter(best, i, s=90, facecolors="white", edgecolors="#12675e", linewidths=1.8,
               label="Smallest of 80 recipes (hindsight)" if i == 0 else None, zorder=2)
    ax.scatter(auto, i, s=30, color="#ad4c25", marker="D", zorder=3,
               label="Automatic encoder" if i == 0 else None)
ax.axvline(1, color="#354854", linewidth=1.15, linestyle="--", label="Plain solid Zstd-3")
ax.set_yticks(range(len(labels)), labels.values())
ax.invert_yaxis()
ax.set_xlim(0.32, 1.17)
ax.xaxis.set_major_formatter(PercentFormatter(1.0))
ax.set_axisbelow(True)
ax.grid(axis="x", alpha=0.2)
ax.spines[["top", "right", "left"]].set_visible(False)
ax.tick_params(axis="y", length=0)
ax.set_xlabel("Archive bytes as a percentage of the same lab's solid Zstd-3 archive")
ax.set_title("Which size gains did the automatic encoder actually capture?",
             loc="left", fontweight="bold", fontsize=15, pad=15)
fig.legend(loc="outside lower center", ncols=3, frameon=False, fontsize=9)
fig.savefig(root / "archive-size.png", dpi=155, facecolor="white")
plt.close(fig)

fig, axes = plt.subplots(2, 2, figsize=(10, 7), layout="constrained")
styles = {
    "Plain codecs / stored": ("#536d89", "o"),
    "Reversible numeric filter": ("#c5722a", "^"),
    "Chunk references": ("#018268", "s"),
    "Automatic choice": ("#8a3887", "D"),
}
for ax, case in zip(axes.flat, ["ripgrep", "silesia-sao", "numeric", "versions"]):
    used = set()
    for row in sorted(points[case], key=lambda r: r["config"] == "auto-sampled-v1"):
        config = row["config"]
        if config.startswith("auto"):
            group = "Automatic choice"
        elif "dedup" in config:
            group = "Chunk references"
        elif any(term in config for term in ("delta", "xor", "shuffle")):
            group = "Reversible numeric filter"
        else:
            group = "Plain codecs / stored"
        color, marker = styles[group]
        auto = group == "Automatic choice"
        ax.scatter(float(row["encode_mib_s"]), int(row["archive_bytes"]) / int(row["input_bytes"]),
                   s=55 if auto else 25, marker=marker, color=color, alpha=1 if auto else 0.62,
                   edgecolors="white" if auto else "none", linewidths=0.8,
                   label=group if group not in used else None)
        used.add(group)
    ax.set_title(labels[case], loc="left", fontsize=11, fontweight="bold")
    ax.set_xscale("log")
    ax.yaxis.set_major_formatter(PercentFormatter(1.0, decimals=0))
    ax.grid(alpha=0.17)
    ax.set_axisbelow(True)
    ax.spines[["top", "right"]].set_visible(False)
fig.supxlabel("Compression throughput in original MiB/s (log scale; faster to the right)", fontsize=10)
fig.supylabel("Archive as a percentage of input bytes (smaller below)", fontsize=10)
fig.suptitle("Size and compression speed across 80 recipes", fontweight="bold", fontsize=15)
handles, names = axes[0, 0].get_legend_handles_labels()
fig.legend(handles, names, loc="outside lower center", ncols=4, frameon=False, fontsize=9)
fig.savefig(root / "tradeoffs.png", dpi=155, facecolor="white")

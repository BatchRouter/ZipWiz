"""Normalize verified ZipWiz research receipts for the browser scorecard."""

from collections import defaultdict
import csv
import hashlib
import json
from math import isfinite
from pathlib import Path, PurePosixPath, PureWindowsPath
import re
from statistics import median, median_low


LANES = {
    "Stock disk comparison": ("disk", "Warm-cache create/extract workflows include process startup and normal writes. bsdtar creates the ZIP and TAR entries and invokes the external LZ4 codec for tar.lz4. OpenZL encodes a single file with a caller-provided path. Format metadata and integrity differ."),
    "Transfer disk comparison": ("disk", "Warm-cache create/extract workflows on public weather measurements and Zstd version trees. OpenZL encodes one file. Format metadata and integrity differ."),
    "Stock codec profiles": ("disk", "Native codec subprocesses compress and decode either the original single file or a prebuilt deterministic PAX TAR stream. Ratios divide by original member bytes. Multi-file output includes compressed TAR framing. Timing excludes TAR construction and extraction."),
    "Stock archive profiles": ("disk", "Stock native archive create/extract workflows include process startup and normal filesystem writes. The displayed bytes are the lower median observed size when two measurements differ. Format metadata and integrity differ."),
    "WinRAR head-to-head": ("disk", "Matched create/extract workflows using RARLAB Rar.exe, native 7-Zip and the frozen ZipWiz CLI. Only fixture blocks with all scheduled trials recorded are included. Format metadata and integrity differ."),
    "Windows program finals": ("disk", "Same-run native create/extract face-off across selected program profiles. Each fixture block is verified before publication. Archive formats and integrity contracts differ by program."),
    "Windows desktop profiles": ("disk", "Vendor console executables and Windows ZIP workflows. The PEA row invokes pea.exe from the PeaZip package. The ZIP shell row uses the compressed-folder COM handler from PowerShell. Timings include process startup and normal writes."),
    "Linux codec profiles": ("disk", "Separate WSL file-to-file codec measurements. Single files are raw input and multi-file cases use a prebuilt deterministic PAX TAR. Ratios divide by original member bytes. Timing excludes TAR construction and extraction."),
    "Linux source codec profiles": ("disk", "Source-built CLI supplements measured separately in WSL. Single files are raw input and multi-file cases use a prebuilt deterministic PAX TAR. Timing excludes TAR construction and extraction."),
    "Linux archive profiles": ("disk", "Separate WSL create/extract workflows. Archive and image formats differ in file metadata and integrity contracts. Times include Linux process startup and normal filesystem activity."),
    "Linux frontend profiles": ("disk", "Separate Linux frontend create/extract workflows. A frontend is credited when its own executable runs. Backend format and startup behavior vary by application."),
    "Linux extractors": ("disk", "Verified restore from prebuilt archives. File size belongs to the archive supplied to the extractor. Only restore timings are measured."),
    "Artifact density challenge": ("disk", "Exploratory Linux disk workflows on ripgrep and Zstd version trees. Compares new ZipWiz density prototypes, the frozen lab, 7-Zip and GNU tar with xz. Results belong to these profile and workload choices."),
    "Typed numeric density": ("disk", "Exploratory numeric density workflows. The caller supplies four interleaved 32-bit fields for the typed transform. Real Hamburg values are the main comparison; generated telemetry is an untuned cross-check."),
    "Text density pilot": ("disk", "Exploratory self-contained 7z text workflows. Compares native PPMd and LZMA2 with a reversible Rust text layout and the same PPMd backend. Dickens is a complete fixture; the separate enwik8 prefix has its own denominator."),
    "Integer density pilot": ("memory", "Exploratory in-memory integer transformations on four interleaved 32-bit channels. Rust and the Blosc2 library baseline use filename and checksum envelopes, with complete encode and decode measured."),
    "Lab screening": ("memory", "80 archive recipes on eight development fixtures. Includes the lab frame, paths and digests. Three measured rounds per combination."),
    "Lab confirmation": ("memory", "Selected archive recipes rerun on the same development fixtures. Seven measured rounds per combination."),
    "Lab scale": ("memory", "All 80 lab recipes on enwik8. This single 100 MB input measures whole-archive encode and decode."),
    "Lab transfer": ("memory", "Eleven frozen archive recipes on public weather measurements and Zstd version trees. Seven measured rounds per combination."),
    "Blosc2 chunk probe": ("memory", "Single-thread native chunks over whole files. The chunk includes filter and codec state. Archive paths and independent integrity digests are outside the format and timings."),
    "Rust lane probe": ("memory", "Whole-file 256 KiB block experiment on four-channel numeric records. Includes stream framing and two BLAKE3 digests. Paths are outside the frame format."),
    "BF16 frame probe": ("memory", "Two tensors from one model layer and a uniform-bit control. Includes a 64-byte frame header and decoded-content checksum. Seven measured rounds per combination."),
    "Header size probe": ("size", "Exploratory file-table replacement. Includes wrapper flags, counts and lengths and preserves the original frames and digests. All variants reconstruct the frozen lab archive."),
    "Selector sample sizes": ("size", "Four aligned windows presented as separate files. The denominator is sampled bytes, and the experiment measures probe size rather than whole-file performance."),
    "CLI smoke sizes": ("size", "Fourteen-file CLI correctness fixture of 12 ripgrep Rust files, an empty file and a Unicode-named text file. Single sizes recorded during verified round trips."),
    "Windows archive pilot": ("disk", "Earlier bsdtar-only pilot on two different generated fixtures, a different core and seven measured repetitions. Includes process startup and ordinary writes."),
    "Zstd layout pilot": ("size", "Levels 1, 3 and 9 from the ripgrep layout reproduction with libzstd 1.5.7. Includes Zstd framing. Archive paths, index and outer metadata are outside the measurement."),
}

HEX_DIGEST = re.compile(r"[0-9a-f]{64}").fullmatch
EXTERNAL_FAMILY_PROGRAMS = {
    "tar/bsdtar": ("bsdtar",),
    "tar/bsdtar + LZ4": ("bsdtar", "LZ4"),
    "7-Zip": ("7-Zip",),
    "OpenZL": ("OpenZL",),
    "WinRAR": ("WinRAR (RAR CLI)",),
    "Zstandard": ("Zstandard",),
    "LZ4": ("LZ4",),
    "Brotli": ("Brotli",),
}
STREAM_FORMATS = {
    "zstd": ("Zstandard", "Zstd"), "lz4": ("LZ4", "LZ4"), "brotli": ("Brotli", "Brotli"),
    "gzip": ("gzip", "gzip"), "pigz": ("pigz", "gzip"), "zopfli": ("Zopfli", "gzip"),
    "bzip2": ("bzip2", "bzip2"), "lbzip2": ("lbzip2", "bzip2"), "pbzip2": ("pbzip2", "bzip2"),
    "xz": ("XZ Utils", "XZ"), "pixz": ("pixz", "XZ"), "lzip": ("lzip", "lzip"),
    "plzip": ("plzip", "lzip"), "pdlzip": ("pdlzip", "lzip"), "lzop": ("lzop", "lzop"),
    "ncompress": ("ncompress", "Unix compress (.Z)"), "lzma-sdk": ("LZMA SDK", "LZMA"),
    "lzfse": ("LZFSE", "LZFSE"), "lrzip": ("lrzip", "lrzip"), "rzip": ("rzip", "rzip"),
    "advancecomp": ("AdvanceCOMP", "gzip"), "snzip": ("snzip", "Snappy"),
    "libdeflate": ("libdeflate-gzip", "gzip"), "snappy-tools": ("snappy-tools", "Snappy"),
    "lzham": ("LZHAM test CLI", "LZHAM"),
}
LINUX_ARCHIVE_PROGRAM = {
    "tar": "GNU tar", "gzip": "gzip", "xz": "XZ Utils", "zstd": "Zstandard",
    "bsdtar": "bsdtar", "zip": "Info-ZIP", "unzip": "Info-ZIP",
    "7z": "7-Zip", "7za": "7-Zip", "7zz": "7-Zip",
    "cpio": "GNU cpio", "bsdcpio": "bsdcpio", "pax": "pax", "lrzip": "lrzip",
    "shar": "GNU sharutils", "uudecode": "GNU sharutils", "arj": "ARJ", "dar": "DAR",
    "mksquashfs": "SquashFS tools", "unsquashfs": "SquashFS tools", "genisoimage": "genisoimage",
    "mkdwarfs": "DwarFS", "dwarfsextract": "DwarFS",
    "borg": "BorgBackup", "restic": "restic", "ar": "GNU ar", "x86_64-linux-gnu-ar": "GNU ar",
    "sh": None, "dash": None, "bwrap": None, "zipwiz-lab": None,
}


def require(condition, context):
    if not condition:
        raise ValueError(f"scorecard receipt validation failed: {context}")


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def matches_text_receipt(path, digest):
    # Git may normalize the recorded CSV line endings on checkout.
    content = path.read_bytes()
    lf = content.replace(b"\r\n", b"\n")
    return any(hashlib.sha256(candidate).hexdigest() == digest
               for candidate in (content, lf, lf.replace(b"\n", b"\r\n")))


def manifest(path):
    cases = read_json(path)["cases"]
    by_name = {case["name"]: case for case in cases}
    require(len(by_name) == len(cases), path.name)
    for case in cases:
        files = case["files"]
        require(len(files) == len({file["path"] for file in files}) == case["file_count"], path.name)
        require(sum(file["bytes"] for file in files) == case["raw_bytes"], path.name)
        require(all(HEX_DIGEST(file["sha256"]) for file in files), path.name)
    return by_name


def stock_format(method):
    if method.startswith("lab/"):
        return "ZipWiz", "ZWLAB v1"
    if method.startswith("zip-"):
        return "tar/bsdtar", "ZIP"
    if method.startswith("7z-"):
        return "7-Zip", "7z"
    if method.startswith("openzl/"):
        return "OpenZL", "OpenZL frame"
    if method.startswith("tar.lz4-"):
        return "tar/bsdtar + LZ4", "tar.lz4"
    if method.startswith("tar."):
        return "tar/bsdtar", method.rsplit("-", 1)[0]
    if method.startswith("tar-zstd-"):
        return "tar/bsdtar", "tar.zst"
    if method.startswith("tar-gzip-"):
        return "tar/bsdtar", "tar.gz"
    if method.startswith("tar-bzip2-"):
        return "tar/bsdtar", "tar.bz2"
    if method.startswith("tar-xz-"):
        return "tar/bsdtar", "tar.xz"
    raise ValueError(f"unrecognized disk recipe {method}")


def trial_issue(case, method, trials, phase, timeout, stem):
    measured = [r for r in trials if r["phase"] == phase]
    reasons = []
    for r in trials:
        if r["verified"] == "1":
            continue
        status = r.get("status") or "verification failed"
        detail = " ".join((r.get("error") or "").split())
        if timeout and (status.endswith("-timeout") or "timed out" in detail.lower()):
            detail = f"{timeout} s cap"
        note = f" ({detail[:160]})" if detail else ""
        reasons.append(f"{r['phase']} round {r['round']}: {status}{note}")
    return {"case": case, "method": method,
            "successful": sum(r["verified"] == "1" for r in measured), "attempted": len(measured),
            "reasons": reasons, "source": f"results/{stem}.csv"}


def build_data(results: Path) -> dict:
    """Return normalized rows and lane descriptions, with links relative to combinations/."""
    rows = []
    provenance = {}
    issues = {}

    def csv_rows(stem):
        with (results / f"{stem}.csv").open(encoding="utf-8-sig", newline="") as handle:
            return list(csv.DictReader(handle))

    def make_row(lane, case, method, style, source, input_bytes, archive_bytes,
                 enc=None, dec=None, n=0, shared=False, **more):
        require(input_bytes > 0 and archive_bytes > 0, (source, case, method))
        require((more.get("scope") == "extract-only" and enc is None
                 and dec is not None and isfinite(dec) and dec > 0 and n > 0)
                or (enc is None and dec is None and n == 0)
                or (enc is not None and dec is not None and isfinite(enc) and isfinite(dec)
                    and enc > 0 and dec > 0 and n > 0), source)
        return dict(lane=lane, case=case, method=method, family=style[0], format=style[1],
                    input=input_bytes, bytes=archive_bytes, enc=enc, dec=dec, n=n,
                    source=source, shared=shared, verified=True, **more)

    def timed(lane, stem, records, rounds, warmup_round, encoded_key, times,
              cell_count, style, shared=True, phase="measure", fixed_size=True, time_scale=1e6,
              scope="round-trip"):
        groups = defaultdict(list)
        for case, method, record in records:
            groups[case, method].append(record)
        require(len(groups) == cell_count, (stem, "cell count", len(groups)))
        expected = [(phase, n) for n in range(1, rounds + 1)]
        if warmup_round is not None:
            expected.append(("warmup", warmup_round))
        for (case, method), trials in sorted(groups.items()):
            require(sorted((r.get("phase", phase), int(r["round"])) for r in trials)
                    == sorted(expected), (stem, case, method, "rounds"))
            inputs = {int(r["input_bytes"]) for r in trials}
            sizes = {int(r[encoded_key]) for r in trials}
            require(len(inputs) == 1 and (not fixed_size or len(sizes) == 1), (stem, case, method, "size"))
            measured = [r for r in trials if r.get("phase", phase) == phase]
            measured_sizes = [int(r[encoded_key]) for r in measured]
            enc, dec = [median(float(r[key]) for r in measured) / time_scale if key else None for key in times]
            rows.append(make_row(lane, case, method, style(method), f"results/{stem}.csv",
                                 inputs.pop(), median_low(measured_sizes), enc, dec, len(measured), shared,
                                 bytesMin=min(measured_sizes), bytesMax=max(measured_sizes), scope=scope))
        return groups

    dev = manifest(results / "fixtures.json")
    transfer = manifest(results / "transfer-fixtures.json")
    scale = manifest(results / "scale-fixtures.json")
    full_cases = dev | transfer | scale
    lab_sha = read_json(results / "matrix-host.json")["binary_sha256"]
    require(HEX_DIGEST(lab_sha), "matrix-host.json")
    for lane in ("Lab screening", "Lab confirmation", "Lab scale", "Lab transfer", "Header size probe"):
        provenance[lane] = f" Frozen lab source 0c55cec, binary SHA-256 {lab_sha}."
    for stem in ("transfer", "scale"):
        require(read_json(results / f"{stem}-host.json")["binary_sha256"] == lab_sha, stem)
    recipes = (results / "recipes.txt").read_text(encoding="utf-8-sig").splitlines()
    transfer_recipes = (results / "transfer-recipes.txt").read_text(encoding="utf-8-sig").splitlines()
    require(len(recipes) == len(set(recipes)) == 80, "recipes.txt")
    require(len(transfer_recipes) == len(set(transfer_recipes)) == 11
            and set(transfer_recipes) <= set(recipes), "transfer-recipes.txt")
    finalists = read_json(results / "finalists.json")
    require(set(finalists) == set(dev) and all(set(ids) <= set(recipes) for ids in finalists.values()), "finalists.json")
    expected_cells = lambda mapping: {(case, method) for case, ids in mapping.items() for method in ids}
    lab_style = ("ZipWiz", "ZWLAB v1")
    lab_sizes = {}
    for lane, stem, fixtures, expected, rounds, count in (
        ("Lab screening", "screen", dev, dict.fromkeys(dev, recipes), 3, 640),
        ("Lab confirmation", "confirmation", dev, finalists, 7, 49),
        ("Lab scale", "scale", scale, dict.fromkeys(scale, recipes), 3, 80),
        ("Lab transfer", "transfer", transfer, dict.fromkeys(transfer, transfer_recipes), 7, 22),
    ):
        records = csv_rows(stem)
        for r in records:
            fixture = fixtures[r["case"]]
            require(r["status"] == "ok" and not r["error"] and HEX_DIGEST(r["archive_blake3"]), stem)
            require((int(r["input_bytes"]), int(r["entries"]))
                    == (fixture["raw_bytes"], fixture["file_count"]), (stem, r["case"]))
        groups = timed(lane, stem, [(r["case"], r["config"], r) for r in records], rounds, 1,
                       "archive_bytes", ("encode_ns", "decode_ns"), count, lambda _: lab_style)
        require(set(groups) == expected_cells(expected), (stem, "fixture/recipe coverage"))
        for key, group in groups.items():
            identities = {(int(r["archive_bytes"]), r["archive_blake3"]) for r in group}
            require(len(identities) == 1, (stem, key, "archive identity"))
            identity = identities.pop()
            require(lab_sizes.setdefault(key, identity) == identity, (stem, key, "cross-run archive identity"))

    for lane, stem, fixtures, count in (
        ("Stock disk comparison", "rivals", dev, 101),
        ("Transfer disk comparison", "transfer-rivals", transfer, 17),
    ):
        metadata = read_json(results / f"{stem}.json")
        require(metadata["exe_sha256"]["lab"] == lab_sha and metadata["warmups"] == 1, stem)
        provenance[lane] = f" Tool SHA-256 values are recorded in {stem}.json."
        records = csv_rows(stem)
        for r in records:
            fixture = fixtures[r["case"]]
            require(r["verified"] == "1" and HEX_DIGEST(r["archive_sha256"]), stem)
            require((int(r["input_bytes"]), int(r["files"]))
                    == (fixture["raw_bytes"], fixture["file_count"]), (stem, r["case"]))
        groups = timed(lane, stem, [(r["case"], r["method"], r) for r in records], metadata["rounds"], 0,
                       "archive_bytes", ("pack_ns", "restore_ns"), count, stock_format, fixed_size=False)
        require(set(groups) == expected_cells(metadata["methods"]), (stem, "fixture/recipe coverage"))
        for (case, method), trials in groups.items():
            if method.startswith("lab/"):
                require(all(int(r["archive_bytes"]) == lab_sizes[case, method.removeprefix("lab/")][0]
                            for r in trials), (stem, case, method))

    # Summary files are written after the raw receipts, including timeout rows.
    # Use them as the publication signal, then aggregate the raw measurements.
    for stem, lane, expected_cases, expected_profiles in (
        ("stock-profiles", "Stock codec profiles", set(full_cases), 20),
        ("linux-streams", "Linux codec profiles", {"ripgrep", "dwd-hamburg", "silesia-dickens"}, None),
        ("linux-streams-source", "Linux source codec profiles", None, None),
    ):
        if not (results / f"{stem}-summary.csv").is_file():
            continue
        host = read_json(results / f"{stem}-host.json")
        inputs = read_json(results / f"{stem}-inputs.json")["cases"]
        profiles = {profile["id"]: profile for profile in host["profiles"]}
        require(len(profiles) == len(host["profiles"]) and set(inputs)
                and set(inputs) <= set(full_cases), stem)
        if expected_cases is not None:
            require(set(inputs) == expected_cases, stem)
        if expected_profiles is not None:
            require(len(profiles) == expected_profiles, stem)
        rounds = host["rounds"]
        require(rounds >= 1 and host["warmups"] == 1, stem)
        require({profile["tool"] for profile in profiles.values()} <= set(host["tools"])
                and all(HEX_DIGEST(v["binary_sha256"]) for v in host["tools"].values()), stem)
        for case, source in inputs.items():
            fixture = full_cases[case]
            require((source["input_bytes"], source["file_count"]) == (fixture["raw_bytes"], fixture["file_count"])
                    and source["input_sha256"] == fixture["path_order_tree_sha256"]
                    and HEX_DIGEST(source["stream_sha256"]), (stem, case))
            if fixture["file_count"] == 1:
                require(source["format"] == "raw" and source["stream_bytes"] == fixture["raw_bytes"]
                        and source["stream_sha256"] == fixture["files"][0]["sha256"], (stem, case, "raw stream"))
            else:
                require(source["format"] == "pax-tar" and source["stream_bytes"] > source["input_bytes"],
                        (stem, case, "TAR stream"))
        candidates = defaultdict(list)
        for r in csv_rows(stem):
            source = inputs[r["case"]]
            require(profiles[r["profile"]]["tool"] == r["tool"], (stem, r["profile"]))
            for key in ("input_bytes", "stream_bytes", "input_sha256", "stream_sha256"):
                require(r[key] == str(source[key]), (stem, r["case"], key))
            require((r["verified"] == "1") == (r["status"] == "ok"), (stem, "status"))
            if r["verified"] == "1":
                require(HEX_DIGEST(r["encoded_sha256"]), (stem, "encoded digest"))
            candidates[r["case"], r["profile"]].append(r)
        require(set(candidates) == {(case, profile) for case in inputs for profile in profiles}, stem)
        published = csv_rows(f"{stem}-summary")
        summary = {(r["case"], r["profile"]): r for r in published}
        require(len(published) == len(summary) == len(candidates) and set(summary) == set(candidates), stem)
        good = []
        included = 0
        incomplete = []
        for (case, method), trials in sorted(candidates.items()):
            require(sorted((r["phase"], int(r["round"])) for r in trials)
                    == [("measured", n) for n in range(1, rounds + 1)] + [("warmup", 0)], (stem, case, method))
            measured = [r for r in trials if r["phase"] == "measured"]
            success = sum(r["verified"] == "1" for r in measured)
            reported = summary[case, method]
            require(int(reported["successful_rounds"]) == success and int(reported["measured_rounds"]) == len(measured)
                    and reported["status"] == ("ok" if success == rounds else "incomplete"), (stem, case, method))
            if all(r["verified"] == "1" for r in trials):
                included += 1
                good.extend((case, method, r) for r in trials)
            else:
                incomplete.append(trial_issue(case, method, trials, "measured", host["timeout_seconds"], stem))
        start = len(rows)
        timed(lane, stem, good, rounds, 0, "encoded_bytes", ("encode_ms", "decode_ms"),
              included, lambda method: STREAM_FORMATS[profiles[method]["tool"]],
              phase="measured", fixed_size=False, time_scale=1)
        for row in rows[start:]:
            source = inputs[row["case"]]
            profile = profiles[row["method"]]
            tool = host["tools"][profile["tool"]]
            row["streamBytes"] = source["stream_bytes"]
            row["inputFraming"] = source["format"]
            row["tool"] = tool.get("binary_member", profile["tool"])
            row["toolVersion"] = tool["version"]
            row["binarySha256"] = tool["binary_sha256"]
            executables = dict.fromkeys([profile["tool"], *(step["tool"]
                                        for step in profile.get("encode", []) + profile.get("decode", []))])
            row["programs"] = [STREAM_FORMATS[tool][0] for tool in executables]
            row["family"] = " + ".join(row["programs"])
            if profile.get("format"):
                row["format"] = profile["format"]
            if source["file_count"] > 1:
                row["format"] = f"TAR + {row['format']}"
        issues[lane] = incomplete
        tool_versions = (host["distribution"] if stem.startswith("linux-streams") else
                         ", ".join(f"{tool} {v['version']}" for tool, v in host["tools"].items()))
        provenance[lane] = (f" {tool_versions}. {len(incomplete)} incomplete combinations excluded. "
                            f"See {stem}.csv and {stem}-host.json. "
                            "Other benchmark processes could share host cache, memory and storage during this run.")

    archive_host_path = results / "archive-profiles-host.json"
    if (results / "archive-profiles-summary.csv").is_file():
        stem = "archive-profiles"
        lane = "Stock archive profiles"
        host = read_json(archive_host_path)
        if host["status"] == "complete":
            for name, key in ((f"{stem}.csv", "raw_sha256"), (f"{stem}-summary.csv", "summary_sha256")):
                require(matches_text_receipt(results / name, host[key]), name)
            tools = host["tools"]
            rival_tools = read_json(results / "rivals.json")["exe_sha256"]
            require(tools["7za"]["sha256"] == rival_tools["7za"]
                    and tools["bsdtar"]["sha256"] == rival_tools["libarchive_cli"], stem)
            require(set(host["cases"]) == set(full_cases) and len(host["profiles"]) == 19
                    and host["timed_rounds"] == 2 and host["unscored_warmups"] == 1, stem)
            for name, info in host["cases"].items():
                require(all(info[key] == full_cases[name][key] for key in
                            ("raw_bytes", "file_count", "path_order_tree_sha256")), (stem, name))
            records = csv_rows(stem)
            require(len(records) == host["verified_rows"] == host["expected_rows"] == 196 * 3, stem)
            for r in records:
                fixture = full_cases[r["case"]]
                require(r["verified"] == "1" and HEX_DIGEST(r["archive_sha256"])
                        and (int(r["input_bytes"]), int(r["files"])) == (fixture["raw_bytes"], fixture["file_count"]), stem)
            start = len(rows)
            groups = timed(lane, stem, [(r["case"], r["method"], r) for r in records], 2, 0,
                           "archive_bytes", ("pack_ns", "restore_ns"), 196, stock_format, fixed_size=False)
            require(set(groups) == {(case, method) for case, info in host["cases"].items()
                                    for method in info["profiles"]}, stem)
            for row in rows[start:]:
                profile = host["profiles"][row["method"]]
                row["tool"] = profile["tool"]
                row["binarySha256"] = tools[profile["tool"]]["sha256"]
                if profile["tool"] == "7za":
                    row["family"] = "7-Zip"
            provenance[lane] = " Tool versions and hashes are in archive-profiles-host.json. The codec sweep could share host cache, memory and storage during this run."

    if (results / "rar-profiles.csv").is_file():
        stem = "rar-profiles"
        lane = "WinRAR head-to-head"
        host = read_json(results / "rar-profiles-host.json")
        profiles = host["profiles"]
        versions = host["tool_versions"]
        hashes = host["exe_sha256"]
        require(hashes["lab"] == lab_sha and all(HEX_DIGEST(v) for v in hashes.values())
                and host["warmups"] == 1 and host["rounds"] >= 1, stem)
        require(set(host["methods"]) == set(host["case_order"]) == set(host["input_tree_sha256"]), stem)
        for case, digest in host["input_tree_sha256"].items():
            require(full_cases[case]["path_order_tree_sha256"] == digest, (stem, case))
        titles = {"rar": ("WinRAR", "RAR CLI (Rar.exe)", "rar"),
                  "sevenzip": ("7-Zip", "7za", "7za"), "lab": ("ZipWiz", "zipwiz-lab", "lab")}
        styles = {}
        for method, profile in profiles.items():
            family = titles[profile["tool"]][0]
            styles[method] = lab_style if family == "ZipWiz" else (family, profile["format"])

        # The runner replaces its CSV atomically after validating a whole case.
        by_case = defaultdict(list)
        for r in csv_rows(stem):
            case = r["case"]
            fixture = full_cases[case]
            require(r["method"] in host["methods"][case] and r["verified"] == "1"
                    and HEX_DIGEST(r["archive_sha256"]) and (int(r["input_bytes"]), int(r["files"]))
                    == (fixture["raw_bytes"], fixture["file_count"]), (stem, case, r["method"]))
            if profiles[r["method"]]["tool"] == "lab":
                require(int(r["archive_bytes"]) == lab_sizes[case, r["method"].removeprefix("lab/")][0], (stem, case))
            by_case[case].append(r)
        all_records = []
        cells = 0
        for case, trials in by_case.items():
            methods = host["methods"][case]
            require(len(trials) == len(methods) * (host["rounds"] + 1)
                    and {r["method"] for r in trials} == set(methods), (stem, case, "complete fixture"))
            all_records.extend((case, r["method"], r) for r in trials)
            cells += len(methods)
        start = len(rows)
        timed(lane, stem, all_records, host["rounds"], 0, "archive_bytes", ("pack_ns", "restore_ns"), cells, styles.get)
        for row in rows[start:]:
            tool = profiles[row["method"]]["tool"]
            _, row["tool"], digest_key = titles[tool]
            row["toolVersion"] = versions[tool]
            row["binarySha256"] = hashes[digest_key]
        provenance[lane] = (f" RARLAB Rar.exe {versions['rar']}, {versions['sevenzip']}, and frozen ZipWiz 0c55cec. "
                            f"{len(by_case)} of {len(host['methods'])} fixture blocks published. See {stem}-host.json for hashes and flags.")
        if host["concurrent_benchmark_cpus_reported_at_start"]:
            provenance[lane] += " Other benchmark processes could share host cache, memory and storage."

    desktop_runs = [("desktop-profiles", "Windows desktop profiles"), ("typed-density", "Typed numeric density"),
                    ("text-density", "Text density pilot")]
    desktop_runs.extend((path.stem.removesuffix("-host"), "Windows program finals")
                        for path in sorted(results.glob("program-finals-*-host.json")))
    for stem, lane in desktop_runs:
        if not (results / f"{stem}-host.json").is_file():
            continue
        host = read_json(results / f"{stem}-host.json")
        profiles, tools = host["profiles"], host["tools"]
        rounds = host["timed_rounds"]
        typed = stem == "typed-density"
        text_density = stem == "text-density"
        require((rounds >= 1 if text_density else rounds == (3 if typed else 2))
                and host["unscored_warmups"] == 1, stem)
        expected = host.get("expected_case_methods", dict.fromkeys(host["cases"], list(profiles)))
        require(set(expected) == set(host["cases"]) and all(set(methods) <= set(profiles)
                for methods in expected.values()), stem)
        require(all(HEX_DIGEST(v["executable_sha256"]) for v in tools.values()), stem)
        if "lab" in tools and not typed:
            require(tools["lab"]["executable_sha256"] == lab_sha, stem)
        for case, info in host["cases"].items():
            if text_density and case == "enwik8-prefix":
                parent, = full_cases["enwik8"]["files"]
                derivation = info["derivation"]
                require(info["file_count"] == 1 and info["raw_bytes"] == 4_194_304
                        and HEX_DIGEST(info["path_order_tree_sha256"]) and HEX_DIGEST(info["file_sha256"])
                        and (derivation["parent_relative_path"], derivation["parent_bytes"], derivation["parent_sha256"])
                        == (parent["path"], parent["bytes"], parent["sha256"])
                        and (derivation["offset"], derivation["length"]) == (0, info["raw_bytes"]), (stem, case, "frozen prefix"))
            else:
                require(all(info[k] == full_cases[case][k] for k in
                            ("file_count", "raw_bytes", "path_order_tree_sha256")), (stem, case))
        families = {"pea": "PEA kernel", "explorer": "Windows compressed-folder shell", "lab": "ZipWiz"}
        formats = {"zip": "ZIP", "jar": "JAR (ZIP)", "pea": "PEA", "7z": "7z", "zwl": "ZWLAB v1",
                   "rar": "RAR5", "rar5": "RAR5", "tar.zst": "tar.zst", "zwtd": "ZWTD"}
        styles = {}
        for method, profile in profiles.items():
            tool = profile["tool"]
            program = tools[tool]["program"]
            if program == "Rust text layout + 7-Zip":
                family = "ZipWiz text layout + 7-Zip"
            else:
                family = "ZipWiz" if program == "ZipWiz typed lab" else families.get(tool, program)
            styles[method] = family, formats.get(profile["extension"].lower(), profile["extension"])
        candidates = defaultdict(list)
        records = csv_rows(stem)
        require(len(records) == host["expected_rows"] == len(expected_cells(expected)) * (rounds + 1)
                and sum(r["verified"] == "1" for r in records) == host["verified_rows"], stem)
        for r in records:
            case, method = r["case"], r["method"]
            fixture = host["cases"][case]
            profile = profiles[method]
            tool = tools[profile["tool"]]
            require(r["program"] == tool["program"] and r["format"] == profile["extension"]
                    and (int(r["files"]), int(r["input_bytes"])) == (fixture["file_count"], fixture["raw_bytes"]), (stem, case, method))
            require((r["status"] == "measured") == (r["verified"] == "1"), (stem, case, method, "status"))
            if r["verified"] == "1":
                require(HEX_DIGEST(r["archive_sha256"]), (stem, case, method, "archive digest"))
                if profile["tool"] == "lab" and not typed:
                    config = next((arg for arg in profile["create"] if arg in recipes), method.removeprefix("lab/"))
                    require(int(r["archive_bytes"]) == lab_sizes[case, config][0], (stem, case, method))
            candidates[case, method].append(r)
        require(set(candidates) == expected_cells(expected), stem)
        good = []
        incomplete = []
        for (case, method), trials in sorted(candidates.items()):
            require(sorted((r["phase"], int(r["round"])) for r in trials)
                    == [("measure", round) for round in range(1, rounds + 1)] + [("warmup", 0)], (stem, case, method))
            if all(r["verified"] == "1" for r in trials):
                good.extend((case, method, r) for r in trials)
            else:
                incomplete.append(trial_issue(case, method, trials, "measure", host["timeout_seconds"], stem))
        replay = "desktop-profiles-replay/desktop-profiles"
        if stem == "desktop-profiles" and (results / f"{replay}-host.json").is_file():
            replay_host = read_json(results / f"{replay}-host.json")
            replay_trials = csv_rows(replay)
            replay_medians = {(r["case"], r["method"]): r for r in csv_rows(f"{replay}-summary")}
            require(len(replay_trials) == replay_host["expected_rows"]
                    and sum(r["verified"] == "1" for r in replay_trials) == replay_host["verified_rows"], replay)
            for item in incomplete:
                key = item["case"], item["method"]
                attempts = [r for r in replay_trials if (r["case"], r["method"]) == key and r["phase"] == "measure"]
                if not attempts:
                    continue
                count = sum(r["verified"] == "1" for r in attempts)
                item["replaySource"] = f"results/{replay}.csv"
                item["replaySummary"] = f"results/{replay}-summary.csv"
                item["replayDoc"] = "desktop-profiles.md#results"
                item["replayNote"] = f"Targeted replay verified {count}/{len(attempts)} measured repetitions."
                if key in replay_medians:
                    cell = replay_medians[key]
                    require(count == len(attempts) == int(cell["n"]), (replay, key))
                    item["replayNote"] += (f" Replay medians were {float(cell['pack_ms']):,.1f} ms create and "
                                           f"{float(cell['restore_ms']):,.1f} ms restore.")
                else:
                    item["replayNote"] += " No verified replay median."
        start = len(rows)
        timed(lane, stem, good, rounds, 0, "archive_bytes", ("pack_ns", "restore_ns"),
              len(candidates) - len(incomplete), styles.get, fixed_size=False)
        for row in rows[start:]:
            tool_id = profiles[row["method"]]["tool"]
            tool = tools[tool_id]
            actual_tools = {"pea": "pea.exe (PeaZip distribution)", "explorer": "powershell.exe / zipfldr.dll"}
            if text_density:
                actual_tools.update(sevenzip="7za", rust_7z="text-density + 7za")
            row["tool"] = actual_tools.get(tool_id, tool.get("executable", tool_id))
            row["toolVersion"] = tool["version"]
            row["binarySha256"] = tool["executable_sha256"]
            # PowerShell hosts the shell component, so its ZIP path does not
            # establish a separate Explorer GUI or external CLI invocation.
            canonical = {"Windows bsdtar": "bsdtar", "WinRAR": "WinRAR (RAR CLI)",
                         "ZipWiz text layout + 7-Zip": "7-Zip"}
            row["programs"] = ([] if tool_id == "explorer" or row["family"] == "ZipWiz" else
                               [canonical.get(row["family"], row["family"])])
            if tool_id == "explorer":
                row["coverageSurfaces"] = ["Windows compressed-folder shell"]
                row["coverageKind"] = "shell-engine"
                row["coverageDetail"] = "zipfldr.dll via Shell.Application COM, hosted by PowerShell"
            if text_density and row["case"] == "enwik8-prefix":
                row["shared"] = False
        issues.setdefault(lane, []).extend(incomplete)
        if stem == "desktop-profiles":
            detail = "See desktop-profiles-host.json for native versions and executable hashes."
        elif typed:
            detail = "See typed-density-host.json for the native binary, known input layout, and tool versions."
        elif text_density:
            detail = "See text-density-host.json for native binaries, transform settings and the pinned prefix."
        else:
            detail = "Per-fixture program-finals host receipts include native versions and executable hashes."
        provenance[lane] = (f" {len(issues[lane])} incomplete combinations excluded. {detail} "
                            "Other benchmark processes could share host cache, memory and storage.")

    for stem, archive_lane in (("linux-archivers", "Linux archive profiles"),
                               ("frontend-profiles", "Linux frontend profiles"),
                               ("density-challenge", "Artifact density challenge")):
        host_path = results / f"{stem}-host.json"
        if not host_path.is_file():
            continue
        host = read_json(host_path)
        methods = {m["id"]: m for m in host["methods"]}
        expected = host["expected_case_methods"]
        rounds = host["measured_rounds"]
        warmups = host["warmups"]
        require(rounds >= 1 and warmups in {0, 1} and set(host["cases"]) == set(expected), stem)
        require(len(methods) == len(host["methods"]) and all(set(ids) <= set(methods) for ids in expected.values()), stem)
        for case, info in host["cases"].items():
            require(all(info[k] == full_cases[case][k] for k in
                        ("file_count", "raw_bytes", "path_order_tree_sha256")), (stem, case))
        candidates = defaultdict(list)
        for r in csv_rows(stem):
            case, method = r["case"], r["method"]
            record = host["cases"][case]
            require((int(r["input_bytes"]), int(r["files"])) == (record["raw_bytes"], record["file_count"])
                    and r["program"] == methods[method]["program"], (stem, case, method))
            r["verified"] = "1" if r["verified"].lower() in {"true", "1"} else "0"
            require((r["status"] == "ok") == (r["verified"] == "1"), (stem, case, method))
            if r["verified"] == "1":
                require(HEX_DIGEST(r["archive_sha256"]), (stem, case, method, "archive digest"))
            candidates[case, method].append(r)
        require(set(candidates) == expected_cells(expected), (stem, "fixture/recipe coverage"))
        good = defaultdict(list)
        incomplete = defaultdict(list)
        styles = {}
        programs_by_method = {}
        source_archives = {}
        for (case, method), trials in sorted(candidates.items()):
            phases = [("measured", n) for n in range(1, rounds + 1)] + [("warmup", 1)] * warmups
            require(sorted((r["phase"], int(r["round"])) for r in trials) == phases, (stem, case, method))
            profile = methods[method]
            extract_only = profile["category"] == "extract-only"
            lane = "Linux extractors" if extract_only else archive_lane
            if any(r["verified"] == "0" for r in trials):
                incomplete[lane].append(trial_issue(case, method, trials, "measured", host["timeout_seconds_per_command"], stem))
                continue
            executables = [PurePosixPath(tool["executable"]).name for tool in profile["tools"]]
            require(executables and all(HEX_DIGEST(tool["binary_sha256"]) for tool in profile["tools"]), (stem, method, "tool hashes"))
            if stem == "linux-archivers" or (stem == "density-challenge" and profile["program"] == "GNU tar"):
                programs = list(dict.fromkeys(LINUX_ARCHIVE_PROGRAM[exe] for exe in executables))
            else:
                primary = {"ZipWiz Lab": None, "ZipWiz": None, "ZipWiz density prototype": None,
                           "unar": "The Unarchiver (unar)",
                           "The Unarchiver": "The Unarchiver (unar)"}
                programs = [primary.get(profile["program"], profile["program"])]
            programs_by_method[method] = [program for program in programs if program]
            if programs_by_method[method]:
                styles[method] = " + ".join(programs_by_method[method]), profile["format"]
            elif stem == "density-challenge":
                styles[method] = "ZipWiz", profile["format"]
            else:
                styles[method] = lab_style
            if extract_only:
                source_archives[case, method], = {(r["source_program"], r["source_format"], r["archive_sha256"])
                                                 for r in trials}
                require(all(not r["pack_ns"] and r["source_program"] and r["source_format"] for r in trials), (stem, case, method))
            good[lane].extend((case, method, r) for r in trials)
        for lane in sorted(set(good) | set(incomplete)):
            extract_only = lane == "Linux extractors"
            start = len(rows)
            cells = len({(case, method) for case, method, _ in good[lane]})
            timed(lane, stem, good[lane], rounds, 1 if warmups else None, "archive_bytes",
                  (None if extract_only else "pack_ns", "restore_ns"), cells, styles.get,
                  shared=not extract_only, phase="measured", fixed_size=extract_only,
                  scope="extract-only" if extract_only else "round-trip")
            for row in rows[start:]:
                method = row["method"]
                profile = methods[method]
                row["category"] = profile["category"]
                row["programs"] = programs_by_method[method]
                row["tool"] = ", ".join(PurePosixPath(t["executable"]).name for t in profile["tools"])
                row["toolVersion"] = "; ".join(t["version"] for t in profile["tools"])
                if method in host.get("lab_config_ids", {}):
                    row["receiptMethod"] = method
                    row["method"] = f"lab/{host['lab_config_ids'][method]}"
                    row["binarySha256"] = profile["tools"][0]["binary_sha256"]
                elif stem == "density-challenge" and row["family"] == "ZipWiz":
                    row["binarySha256"] = profile["tools"][0]["binary_sha256"]
                if extract_only:
                    producer, fmt, digest = source_archives[row["case"], method]
                    row.update(sourceProgram=producer, sourceFormat=fmt, sourceArchiveSha256=digest, format=fmt)
            issues[lane] = incomplete[lane]
            system = host.get("distribution") or host.get("platform", "Linux")
            build = ""
            if host.get("frozen_lab_revision"):
                build = f" Frozen control source {host['frozen_lab_revision']}."
            elif host.get("lab_revision"):
                build = f" ZipWiz source {host['lab_revision']}."
            provenance[lane] = (f" {system}.{build} {len(incomplete[lane])} incomplete combinations excluded. "
                                f"See {stem}-host.json for tool versions and binary hashes.")

    blosc = csv_rows("specialist-blosc2")
    for r in blosc:
        fixture = full_cases[r["case"]]
        file, = fixture["files"]
        require(r["verified"] == "True" and not r["error"] and r["filename"] == file["path"]
                and r["input_sha256"] == file["sha256"] and int(r["input_bytes"]) == file["bytes"], r["case"])
    timed("Blosc2 chunk probe", "specialist-blosc2",
          [(r["case"], f"{r['codec']} {r['clevel']} / {r['filter']} / {r['split_mode']}", r) for r in blosc],
          7, 1, "encoded_bytes", ("encode_ns", "decode_ns"), 72, lambda _: ("Blosc2", "Blosc2 chunk"),
          phase="measured")
    bindings, = {r["python_blosc2"] for r in blosc}
    native, = {r["c_blosc2"] for r in blosc}
    provenance["Blosc2 chunk probe"] = f" Python-Blosc2 {bindings} and C-Blosc2 {native}."

    bf16 = csv_rows("bf16")
    tensors = read_json(results / "bf16-fixtures.json")["fixtures"]
    for r in bf16:
        require(int(r["input_bytes"]) == tensors[r["fixture"]]["bytes"]
                and int(r["frame_bytes"]) == 64 + int(r["first_payload_bytes"]) + int(r["second_payload_bytes"]), r["fixture"])
    groups = timed("BF16 frame probe", "bf16", [(r["fixture"], r["recipe"], r) for r in bf16],
                   7, None, "frame_bytes", ("encode_ns", "decode_ns"), 33,
                   lambda _: ("ZipWiz", "BF16 probe frame"), False)
    for fixture in tensors:
        require(sum(case == fixture for case, _ in groups) == 11, fixture)

    lane_cases = {full_cases[case]["files"][0]["path"]: case for case in ("dwd-hamburg", "numeric")}
    lane_records = csv_rows("lane-probe")
    lane_digests = {}
    for r in lane_records:
        case = lane_cases[r["fixture"]]
        require(r["verified"] == "true" and HEX_DIGEST(r["input_blake3"])
                and int(r["block_bytes"]) == 262144 and int(r["input_bytes"]) == full_cases[case]["raw_bytes"], case)
        require(lane_digests.setdefault(case, r["input_blake3"]) == r["input_blake3"], case)
    timed("Rust lane probe", "lane-probe", [(lane_cases[r["fixture"]], r["recipe"], r) for r in lane_records],
          7, 0, "archive_bytes", ("encode_ns", "decode_ns"), 20,
          lambda _: ("ZipWiz", "Rust lane probe frame"), phase="measured")
    for lane, stem in (("Rust lane probe", "lane-probe"), ("BF16 frame probe", "bf16")):
        binary = read_json(results / f"{stem}-host.json")["binary_sha256"]
        require(HEX_DIGEST(binary), stem)
        provenance[lane] = f" Probe binary SHA-256 {binary}."

    if (results / "integer-density-summary.csv").is_file():
        stem = "integer-density"
        lane = "Integer density pilot"
        host = read_json(results / "integer-density-host.json")
        cases = host["cases"]
        require(host["rounds"] == 3 and host["warmups"] == 1
                and set(cases) == {"dwd-hamburg", "numeric"}
                and HEX_DIGEST(host["crate_binary_sha256"]), stem)
        methods = host["methods"]
        require(len(methods) == len(set(methods)) == 6, stem)
        for case, info in cases.items():
            file, = full_cases[case]["files"]
            require((info["filename"], info["input_bytes"], info["input_sha256"])
                    == (file["path"], file["bytes"], file["sha256"]), (stem, case))
        records = csv_rows(stem)
        for r in records:
            info = cases[r["case"]]
            require(r["verified"] == "1" and int(r["input_bytes"]) == info["input_bytes"]
                    and r["input_sha256"] == info["input_sha256"], (stem, r["case"]))
        start = len(rows)
        groups = timed(lane, stem, [(r["case"], r["method"], r) for r in records], 3, 0,
                       "archive_bytes", ("encode_ns", "decode_ns"), 12,
                       lambda method: ("Blosc2" if method.startswith("blosc2-") else "ZipWiz",
                                       "Integer pilot archive"), phase="measured")
        require(set(groups) == {(case, method) for case in cases for method in methods}, stem)
        for row in rows[start:]:
            if row["family"] == "ZipWiz":
                row["binarySha256"] = host["crate_binary_sha256"]
        provenance[lane] = (f" Rust binary SHA-256 {host['crate_binary_sha256']}, Zstandard {host['zstd_version']}, "
                            f"Python-Blosc2 {host['python_blosc2']}, C-Blosc2 {host['c_blosc2']}.")

    header = csv_rows("header-probe")
    require(len(header) == 28 and {r["case"] for r in header}
            == {"tiny-structured", "ripgrep", "silesia-sao", "zstd-releases"}, "header-probe")
    for r in header:
        case = full_cases[r["case"]]
        require(r["verified"] == "1" and r["frozen_binary_sha256"] == lab_sha
                and int(r["original_archive_bytes"]) == lab_sizes[r["case"], r["config"]][0]
                and int(r["input_bytes"]) == case["raw_bytes"] and int(r["entries"]) == case["file_count"], "header-probe")
        require(int(r["archive_bytes"]) == sum(int(r[k]) for k in
                ("envelope_bytes", "stored_table_bytes", "unchanged_tail_bytes")), "header-probe")
        style = lab_style if r["method"] == "original" else ("ZipWiz", "Header probe wrapper")
        rows.append(make_row("Header size probe", r["case"], f"{r['config']} / {r['method']}", style,
                             "results/header-probe.csv", int(r["input_bytes"]), int(r["archive_bytes"]), shared=True))

    probes = csv_rows("probe-audit")
    require(len(probes) == 80 and {r["case"] for r in probes}
            == {"silesia-sao", "silesia-dickens", "silesia-samba", "numeric"}, "probe-audit")
    for r in probes:
        width = int(r["window_bytes"])
        require(width in {2048, 8192, 32768, 131072} and int(r["sample_input_bytes"]) == 4 * width, "probe-audit")
        rows.append(make_row("Selector sample sizes", f"{r['case']}/4x{width}", r["config"], lab_style,
                             "results/probe-audit.csv", 4 * width, int(r["archive_bytes"])))

    smoke_path = results / "cli-smoke.csv"
    if smoke_path.is_file():
        smoke = csv_rows("cli-smoke")
        require(len(smoke) == 80 and {r["config"] for r in smoke} == set(recipes), "cli-smoke")
        # cli_smoke.py copied the first 12 .rs paths in Windows Path order.
        rust = sorted((f for f in dev["ripgrep"]["files"] if f["path"].endswith(".rs")),
                      key=lambda f: PureWindowsPath(f["path"]))[:12]
        require(len(rust) == 12, "cli-smoke fixture")
        input_bytes = sum(f["bytes"] for f in rust) + len("ZipWiz ↔ Rust".encode())
        for r in smoke:
            require(r["verified"] == "1" and r["members"] == "14" and HEX_DIGEST(r["archive_sha256"]), "cli-smoke")
            rows.append(make_row("CLI smoke sizes", "cli-smoke/ripgrep-subset", r["config"], lab_style,
                                 "results/cli-smoke.csv", input_bytes, int(r["archive_bytes"])))

    zipwiz = results.parent.parent
    baseline_path = zipwiz / "windows-baselines.json"
    if baseline_path.is_file():
        pilot = read_json(baseline_path)
        require(HEX_DIGEST(pilot["archiver_sha256"]) and len(pilot["cases"]) == 2, baseline_path.name)
        provenance["Windows archive pilot"] = f" bsdtar binary SHA-256 {pilot['archiver_sha256']}."
        for case, details in sorted(pilot["cases"].items()):
            require(HEX_DIGEST(details["manifest_sha256"]), case)
            methods = defaultdict(list)
            for sample in details["samples"]:
                require(sample["files_sha256_verified"] and HEX_DIGEST(sample["sha256"]), case)
                methods[sample["name"]].append(sample)
            require(set(methods) == set(pilot["compression_configs"]), case)
            for method, samples in sorted(methods.items()):
                require(sorted((s["rep"], s["warmup"]) for s in samples)
                        == [(n, n == 0) for n in range(pilot["repeats"] + 1)], (case, method))
                measured = [s for s in samples if not s["warmup"]]
                rows.append(make_row("Windows archive pilot", f"windows-pilot/{case}", method, stock_format(method),
                                     "../windows-baselines.json", details["input_bytes"],
                                     int(median(s["archive_bytes"] for s in measured)),
                                     median(s["create_ms"] for s in measured), median(s["restore_ms"] for s in measured),
                                     len(measured)))

    layout_path = results / "layout-pilot.csv"
    if layout_path.is_file():
        layout = csv_rows("layout-pilot")
        require(len(layout) == 27 and {r["level"] for r in layout} == {"1", "3", "9"}
                and len({r["layout"] for r in layout}) == 9, "layout-pilot")
        input_bytes = dev["ripgrep"]["raw_bytes"]
        for r in layout:
            if r["layout"] == "per_file":
                label = "one frame per file"
            else:
                order, block = r["layout"].rsplit("_", 1)
                require(order in {"path", "suffix_then_path"}
                        and int(block) in {65536, 262144, 1048576, input_bytes}, r["layout"])
                extent = "one solid frame" if int(block) == input_bytes else f"{int(block) // 1024} KiB frames"
                label = f"{order.replace('_', ' ')} order / {extent}"
            rows.append(make_row("Zstd layout pilot", "layout-pilot/ripgrep", f"Zstd {r['level']} / {label}",
                                 ("libzstd", "Zstd frames"), "results/layout-pilot.csv",
                                 input_bytes, int(r["compressed_payload_bytes"]), frames=int(r["frame_count"])))

    require(len(rows) == len({(r["lane"], r["case"], r["method"]) for r in rows}), "duplicate display key")
    lanes = {lane: {"kind": kind, "note": note + provenance.get(lane, "")} for lane, (kind, note) in LANES.items()
             if any(r["lane"] == lane for r in rows) or issues.get(lane)}
    for lane, failures in issues.items():
        if failures:
            lanes[lane]["issues"] = failures
    round_trip_programs = set()
    extraction_programs = set()
    coverage_surfaces = set()
    eligible_cohorts = defaultdict(set)
    for row in rows:
        coverage_surfaces.update(row.get("coverageSurfaces", ()))
        measured_programs = row.get("programs", EXTERNAL_FAMILY_PROGRAMS.get(row["family"], ()))
        disk_comparison = LANES[row["lane"]][0] == "disk"
        primary = measured_programs[0] if measured_programs else None
        if row["family"] in {"ZipWiz", "ZipWiz text layout + 7-Zip"} and (disk_comparison or row["lane"].startswith("Lab ")):
            primary = "ZipWiz"
        row["primaryProgram"] = primary
        row["programLeaderboardEligible"] = bool(
            primary and disk_comparison and row.get("scope") != "extract-only"
            and row["verified"] and row["n"] >= 2 and row["enc"] is not None and row["dec"] is not None
        )
        if row["programLeaderboardEligible"]:
            eligible_cohorts[row["lane"], row["case"], row["input"]].add(primary)
        if measured_programs:
            row["programs"] = list(measured_programs)
            if row.get("scope") == "extract-only":
                extraction_programs.update(measured_programs)
            elif row["enc"] is not None and row["dec"] is not None:
                round_trip_programs.update(measured_programs)
    density_lanes = {"Artifact density challenge", "Typed numeric density", "Text density pilot"}
    for row in rows:
        if row["lane"] in density_lanes and len(eligible_cohorts[row["lane"], row["case"], row["input"]]) < 2:
            row["programLeaderboardEligible"] = False
    programs = round_trip_programs | extraction_programs
    return {"rows": rows, "lanes": lanes, "externalPrograms": sorted(programs, key=str.casefold),
            "externalProgramCount": len(programs),
            "roundTripExternalPrograms": sorted(round_trip_programs, key=str.casefold),
            "extractionOnlyExternalPrograms": sorted(extraction_programs - round_trip_programs, key=str.casefold),
            "coverageSurfaces": sorted(coverage_surfaces, key=str.casefold)}

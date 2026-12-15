<p align="center"><img src="../../../assets/zipwiz.svg" width="64" height="64" alt="ZipWiz"></p>

# ZipWiz compression experiments

BatchRouter · Windows x86-64 CPU study · 12 December 2026

[See the Top 5 and who won on size, creation and extraction](top5.html). The leaderboard compares seven Windows programs on a 212-file source tree, Dickens text and Hamburg weather records. First place scores 100 and last place scores 0. Open the interactive explorer to change the scoring weights, see every tested setting or compare a particular workload. All pages work offline. [Interactive graphs and results](benchmarks.html#top5) · [Scores across workloads](scores.html) · [Software coverage](software.html) · [Scoring formula](scoring.md)

We compared **80 encoder recipes on the same eight inputs**, including substantial single files and multi-file trees, then ran a second independent set of timings for the finalists. The Rust lab creates an actual self-contained byte stream with paths, framing, checksums and backreferences. Its decoder must reconstruct all input names and bytes. This makes the file-size comparisons stronger than the frame-only measurements in the first study. The lab reads regular-file data into memory and has no selective extraction index. [Research protocol and sources](protocol.md) · [Fixture descriptions](fixtures.md) · [Full 640-cell table](results/screen-summary.csv)

**What to build first.** Give the general archive a compact filename table and a choice of Store or Zstd. Prototype an optional filter for fixed-width measurement records. The strongest improvements came from representing paths and numeric fields more efficiently before compression. The automatic encoder missed both a useful transform on real measurements and useful duplicate chunks in a real source tree. Keep that selector experimental until it can earn back its probing costs on previously unseen inputs. [Product plan](../product-plan.md) · [Engineering checklist](https://github.com/BatchRouter/CoreWiz/blob/43f0ecd1dc7f4f589213ad23d0bfe585875acf11/.fleet/zipwiz-research.md)

## What changed when we combined methods

The table gives complete **lab archive** sizes and median in-memory times from seven fresh measured rounds on the same host. Each comparison holds the codec level and control layout fixed within the pair. Times include compression/decompression, the lab's integrity work and normal allocation. Separate archive-to-disk timings are needed for desktop expectations. [Finalist measurements](results/confirmation-summary.csv)

| Input and change | Archive bytes, control → treatment | Create ms | Restore ms | Interpretation |
| --- | ---: | ---: | ---: | --- |
| Four-channel telemetry, predict each 32-bit lane from its previous value, then byte shuffle; 256 KiB Zstd-3 frames | 8,396,369 → **3,179,117** | 93.65 → **61.84** | 33.03 → **30.00** | Shuffle alone produced 8,119,235 bytes. Prediction alone produced 3,319,317. Most of the size gain came from the correctly aligned predictor. |
| Edited versions, enable exact chunk references on the same content-defined Zstd-3 frames | 12,486,796 → **6,287,265** | 24.74 → **22.65** | 10.45 → 10.37 | Fixed 64 KiB boundaries with references produced exactly the same 12,497,798 bytes as their no-reference control. Boundary alignment mattered on this generated insertion workload. |
| Real SAO catalog, transpose the 28 byte positions of each record before file-level Zstd-3 | 5,527,614 → **4,709,578** | 52.02 → **28.29** | 15.38 → **12.83** | The width was supplied from the published schema. Preserving the first 28 bytes separately yielded 4,714,098 bytes. This simplified filter is directly comparable to a full schema-aware compressor in the stock-tool lane. |
| ripgrep, group file data into 256 KiB path-ordered frames instead of one frame per file at Zstd-3 | 677,755 → **607,108** | 11.04 → **10.28** | 4.73 → **3.94** | Suffix ordering saved a further 12,310 bytes here. A single solid Zstd-3 frame was smaller again at 555,121 bytes. |

Across the real Dickens and Samba single files, standard Zstd level 8 produced the smallest lab outputs. On Dickens, solid level 8 yielded 3,308,790 bytes versus 3,663,618 at level 3, while median creation increased from 60.40 to 240.78 ms. For the opaque mix, the entire gap from solid level 3 to the smallest measured recipe was 1,898 bytes out of 5.78 million. These cases justify keeping a simple general path and a cheap store option.

![Archive sizes for the automatic policy and the hindsight best recipe on each fixture](results/archive-size.png)

## Which choices the automatic encoder made

The selector inspects data without using filename extensions, and all probing counts toward create time. For generated telemetry it chose channel prediction and shuffle. For the generated version tree it chose content-defined boundaries, exact references and Zstd. Both choices matched the smallest measured output on that fixture. On Dickens, Samba and ripgrep it used 256 KiB Zstd-3 frames; a larger history or higher effort produced smaller files. It chose Store on the mixed opaque fixture, which sacrificed about 2% in size relative to solid Zstd-3. It missed the layout opportunity in the real star catalog. [Policy implementation](src/selector.rs) · [Every result including ties](results/screen-summary.csv)

The number of distinct byte streams among the 80 settings ranged from **50** on the tiny structured files to **77** on the opaque mix. Some settings naturally coincide on single files, small inputs, or data where a fallback never triggers. Recipes sharing a digest produced the same bytes; their timing differences are unsuitable evidence of an encoding advantage.

A separate CLI diagnostic tried four evenly distributed, aligned samples at each of 2, 8, 32 and 128 KiB per sample. On the SAO catalog the record transform never beat plain grouped Zstd-3 by the selector's required 8%, even at the largest sample size. At four 8 KiB samples the candidate produced 26,631 bytes versus 26,752. At four 128 KiB samples it produced 410,517 versus 393,158. On the full catalog, both the header-aware transform and a blind record transpose beat plain file-level Zstd-3. The selector only tried the header-aware variant. Increasing the sample budget alone would have given the same decision among its existing candidates in this diagnostic. All 80 sampled archives restored exactly. [Sample measurements](results/probe-audit.csv) · [Sampling procedure](probe_audit.py)

## What held up on independent data

The additional large-file lane ran **every one of the 80 recipes** on all 100,000,000 bytes of enwik8. Each of 320 encode/restore runs matched the original. Whole-file Zstd-8 produced the smallest distinct output at 31,586,191 bytes, with median encode/restore times of 2.076 s / 0.176 s. Whole-file Zstd-3 produced 35,419,538 bytes in 0.561 s and restored in 0.180 s. At level 1 it created 40,662,848 bytes in 0.343 s. This text input rewarded a long match history; applying numeric transforms blindly generally cost bytes. [Scale results for all recipes](results/scale-summary.csv) · [Large-file identity](results/scale-fixtures.json)

We froze eleven recipes and the existing binary before measuring two further workloads. Each cell has one warmup, seven timed repetitions and an exact restore check. The weather input is a lossless integer representation of four published DWD measurement columns. The denominator is its 8,414,208 binary bytes. The release tree contains the regular files from three actual Zstandard versions. [Transfer data and DWD attribution](validation_fixtures.md) · [All 22 transfer comparisons](results/transfer-summary.csv)

| Independent observation | Complete lab bytes | Median create / restore |
| --- | ---: | ---: |
| Hamburg weather, plain 256 KiB Zstd-3 | 3,055,938 | 47.64 / 16.06 ms |
| Same frames and level, shuffle the four byte positions of each word | **2,193,298** | **11.77 / 7.80 ms** |
| Same frames and level, predict each channel first and shuffle | 2,457,085 | 37.56 / 17.21 ms |
| Three Zstd releases, CDC frames with Zstd-3, no references | 7,721,341 | 87.99 / 29.61 ms |
| Same CDC frames and codec, enable exact chunk references | **5,921,492** | **87.96 / 36.21 ms** |
| Same releases, plain solid Zstd-3 | 6,728,605 | 84.12 / 36.07 ms |

On the real measurements the simpler shuffle was 28.2% smaller than matched plain Zstd-3 and took about a quarter of its creation time. The selector picked the more complicated predictor, and consequently missed a better, faster recipe. On the real release tree references saved 23.3% versus the same chunking without references; restoring took about 22% longer. The automatic selector missed this reference opportunity too and produced 7,349,258 bytes. Both observations are reasons to continue the mechanisms while revising the selection policy.

## Comparison with programs people can use now

The Windows filesystem lane ran 101 tool/workload cells and verified 404 complete restores, including warmups. Three timed repeats used the same Ryzen core, warm filesystem cache and fresh outputs. Each size below includes everything its format requires to decode the tested content. ZIP, TAR, 7z and the research format represent paths and metadata differently. OpenZL's single-stream profiles rely on the caller for the filename. The external LZ4 program used by this Windows bsdtar build adds launch/pipe costs. [Full tool comparison](results/rivals-summary.csv) · [Raw receipts](results/rivals.csv) · [Tool hashes and options](results/rivals.json)

| Workload | Comparison | Archive bytes | Median process create / extract |
| --- | --- | ---: | ---: |
| Generated telemetry | Automatic Rust lab | **3,179,117** | **77.3 / 50.6 ms** |
| Same input | 7z LZMA2 level 5 / tar.zst level 3 | 3,954,854 / 8,125,415 | 3,686.2 / 196.2 ms and 138.7 / 52.6 ms respectively |
| Generated versions | Rust CDC + references + Zstd-3 | 6,287,265 | 46.4 / 49.3 ms |
| Same input | tar.zst level 9 / 7z LZMA2 level 5 | **2,662,261 / 2,559,655** | 37.2 / 48.2 ms and 1,671.9 / 110.9 ms respectively |
| Real star catalog | Rust record transpose / OpenZL SAO profile | 4,709,578 / **3,513,048** | 44.0 / 35.4 ms and 51.0 / 34.6 ms respectively |
| 864 tiny structured files | Smallest screened Rust / tar.zst level 9 | 45,190 / **20,498** | See per-method raw timings |

The version tree is an important counterexample. Adding deduplication substantially improved the lab baseline, yet a stock single tar stream with higher-effort Zstd dominated it on that same generated tree. On the real star catalog, structured preprocessing helped the lab and the specialist went further. An archive should expose these comparisons, including its losses, when describing which workloads to use it for. [7-Zip release](https://github.com/ip7z/7zip/releases/tag/26.06) · [OpenZL release](https://github.com/facebook/openzl/releases/tag/v0.3.0) · [LZ4 release](https://github.com/lz4/lz4/releases/tag/v1.11.1)

We also ran 17 direct-to-disk comparisons on the two transfer fixtures, verifying all 68 restores. On the three actual Zstd releases, the lab's chunk references yielded **5,921,492 bytes in 329 ms**, just under tar.zst-9 at **5,963,869 bytes in 681 ms**. 7z LZMA2-5 reached **1,917,121 bytes in 5.20 s**. Median restores took 0.90 s, 0.92 s and 1.62 s respectively. On the weather records the lab's four-byte shuffle took 28.65 ms to write 2,193,298 bytes. 7z wrote a much smaller 1,330,733 bytes in 3.34 s. These real-archive measurements use the original 80-recipe CLI. The later typed-stream probes below have their own framing and timing. [Transfer tool comparisons](results/transfer-rivals-summary.csv) · [Individual process timings](results/transfer-rivals.csv)

[Size versus creation speed across all 80 recipes on four fixtures](results/tradeoffs.png)

The later [native stream settings sweep](stock-profiles.md) exposed another strong control. On the three real Zstd source releases, changing from ordinary Zstd-3 to the same level with a longer match window reduced the canonical TAR stream from **6,729,657 to 2,353,806 bytes**. On enwik8 the reduction was under 1%. The release-tree result makes long-distance matching a necessary baseline before adopting a permanent chunk-reference format. On enwik8, Brotli quality 6 produced 30,969,374 bytes and Zstd-9 produced 31,085,068. Two high-effort profiles hit the 45-second per-operation limit in at least one measured repetition. [Settings and measured repetitions](results/stock-profiles-summary.csv)

The [Windows head-to-head run](rar-profiles.md) used the signed RAR command-line executable distributed with WinRAR 7.23. On ripgrep, 7z LZMA2-5 produced 429,687 bytes, RAR5 solid best produced 463,891 bytes and ZipWiz solid Zstd-3 produced 555,121 bytes. Median create/restore times were 975/324 ms, 962/415 ms and 97/215 ms respectively. Across the 11 workloads in this three-program comparison, 7-Zip produced the smallest archive seven times and WinRAR four times. ZipWiz created and extracted fastest on all eleven. In the separate seven-program finals on Hamburg records, Windows bsdtar was fastest in both directions. [Three-program measurements](results/rar-profiles-summary.csv) · [Seven-program settings and results](program-finals.md)

## Experiments prompted by the results

The [software landscape](software-landscape.md) distinguishes programs, formats and underlying codecs. The direct Windows desktop comparison illustrates the difference: NanaZip and 7-Zip are distinct executables, and at the tested ZIP settings they produced byte-identical archives on all three input trees. Codec agreement does not erase differences in startup time, desktop behavior or supported operations. The native PEA executable distributed with PeaZip, the Bandizip console, the PowerShell Archive module and the Windows compressed-folder shell have their own measured scopes. Their rows identify how each operation was invoked. [Windows desktop program measurements](results/desktop-profiles-summary.csv)

### What happened when we combined techniques

The source-tree experiment combined prefix-coded filenames, grouping by file type, references for identical files and one solid LZMA2 stream. The same Rust/XZ setting made a **410,465-byte** ripgrep archive and a **1,869,325-byte** archive of three Zstandard releases. The smallest matched native 7-Zip outputs used **413,891** and **1,889,102 bytes**. The prototype was 0.83% and 1.05% smaller. It packed more slowly on ripgrep, more quickly on the release tree, and extracted more slowly on both. These comparisons verified regular-file names and contents; the prototype’s format omits permissions, timestamps and empty-directory entries. [Dense source archives](density-challenge.md) · [All measured combinations](combinations.html#dense)

The [compression combinations page](combinations.html#dense) shows which steps helped on the same input. On the real weather file, separating the 16 byte positions in each record, storing differences down each stream and compressing them with Zstd-16 made a complete **1,115,774-byte archive**. RAR5 best produced **1,253,585 bytes**. The Rust setting also packed and restored faster in this comparison. Selecting this transform requires knowing the record layout. Blosc2's earlier specialist chunk reached 1,100,897 bytes and carried different metadata. [Complete typed archives](typed-density.md) · [Blosc byte-delta filtering](https://blosc.org/posts/bytedelta-enhance-compression-toolset/)

On Dickens, the Rust text layout separated letter case and used tokens for up to 2,048 repeated words. Feeding that representation to PPMd produced **2,377,353 bytes**. Giving exactly the same PPMd backend the original text produced **2,328,322 bytes**. The dictionary reduced creation time in this run, and the simpler representation won on size. Prior word-replacement research motivated this test and used a different transformation. [Matched text experiments](text-density.md) · [Revisiting dictionary-based compression](https://sun.aei.polsl.pl/~sdeor/pub/sgd05.pdf)

The integer experiment preserves the same four-channel weather input by storing each sensor’s change from the previous observation. A reversible signed mapping puts small positive and negative changes near zero. Variable-width integers then use few bytes for these common changes, and Zstd-16 compresses the whole representation. Counting the filename, format header and two SHA-256 digests, the archive was **1,036,433 bytes**, versus **1,101,009** for the equally wrapped Blosc2 byte-delta baseline. In the matched in-memory trial the Rust encoder took 492 ms versus 607 ms, while decoding took 11.8 ms versus 10.8 ms. The same fixed representation produced **1,708,376 versus 1,824,154 bytes** on the generated telemetry control. A second-order predictor made the Hamburg archive larger than the first-order predictor with the same packing. [Integer experiment and raw measurements](integer-density.md)

### Encode the paths as well as the file data

In the original solid Zstd-3 archive of 864 tiny files, the filename and size table occupied **30,528 of 48,916 bytes**. We kept the compressed file data, frames and digests byte-identical and changed only the representation of the table. Zstd-3 on the existing table produced a 21,648-byte archive. Recording the shared prefix with the preceding path, using variable-length integers and compressing that table produced **20,071 bytes**, 59.0% smaller than the control. Stock tar.zst-9 used 20,498 bytes on the same input. On ripgrep and the three Zstd releases this treatment saved roughly 1.2% and 1.3%. On a single-member star catalog its wrapper added six bytes. The 24 experimental wrappers reconstructed the original archives exactly. This was a size-only test; paging, cold listing latency and selective reads still need measurements before freezing the index. [Measurements](results/header-probe.csv) · [Probe](header_probe.py) · [Git path-prefix encoding](https://git-scm.com/docs/gitformat-index) · [Unsigned variable-length integers](https://protobuf.dev/programming-guides/encoding/#base-128-varints)

### Compress each byte position of a measurement record

We ran 18 Blosc2 recipes on four inputs to see what a mature numeric compressor already achieves. On the real weather records Blosc2 with LZ4, shuffle and ByteDelta produced **1,998,718 bytes in 4.73 ms**, restoring in 3.11 ms. Its densest tested buffer used 1,100,897 bytes and took 604.54 ms to create. That result led to a new ten-recipe Rust probe. Every 256 KiB block can transpose the 16 byte positions of a four-channel record, subtract the preceding byte within each position, then send all positions together or separately to Zstd. Splitting permits each position to choose raw storage independently. These focused probes take a known record width. [Blosc measurements](results/specialist-blosc2-summary.csv) · [Rust implementation](src/bin/lane-probe.rs) · [Blosc ByteDelta](https://blosc.org/posts/bytedelta-enhance-compression-toolset/)

| Rust probe on Hamburg weather | Frame bytes | Median create / restore |
| --- | ---: | ---: |
| Plain Zstd-3 | 3,055,436 | 49.66 / 17.46 ms |
| Transpose 16 byte positions, code them separately with Zstd-3 | 1,875,822 | 17.93 / 18.18 ms |
| Same layout and level, add bytewise prediction | **1,190,374** | **20.01 / 21.19 ms** |
| Same prediction and split, increase effort to Zstd-8 | 1,153,798 | 118.54 / 20.61 ms |

At Zstd-3, prediction cut bytes another 36.5% relative to the split-transpose control on the real weather measurements and 39.5% on generated telemetry. Separating the predicted streams provided a smaller additional gain over coding them together, 1.5% and 5.2% respectively. Against the Rust probe's plain Zstd-3, the weather result was **61.0% smaller**, took **60% less time to create**, and took **21% longer to restore**. These measurements include the Rust frame's two integrity digests and exclude filenames. Blosc2 measures its native chunk API without these digests or archive paths. Its wrapper settings use different native Zstd levels. Compare relative changes within each implementation. A roughly 20-second dependency build overlapped part of the Blosc2 run on this shared machine. Treat its timing medians as indicative. Encoded byte counts stayed constant across rounds. [All 20 Rust comparisons](results/lane-probe-summary.csv) · [Raw Rust trials](results/lane-probe.csv) · [Exact Blosc level mapping](https://github.com/Blosc/c-blosc2/blob/365a4030f8b1aa684b5fd922d3b8c1feeef480f2/blosc/blosc2.c#L718-L740)

### Test a recent paper against a strong simple alternative

The Poppins paper, revised 10 December, describes an existing DietGPU technique for separating the exponent of a BF16 weight from its sign and fraction. We implemented that bit rearrangement in Rust and paired it with CPU Zstd. On two complete public Qwen tensors the resulting frames totaled **7,046,185 bytes** versus **8,083,630** for plain Zstd-1 and **7,088,533** for the two ordinary byte positions coded independently. The improvement was **12.83%** over plain Zstd and **0.60%** over the stronger control. Against plain Zstd, encoding took 1.73–1.82 times as long and decoding took 0.58–0.70 times as long. On uniform bit patterns, adaptive storage recovered Store size while consuming more CPU. Both tensors came from one layer of one model. Keep the specialization behind a typed-input experiment until it proves worthwhile on other models. [Method, timings and replay](bf16-method.md) · [Raw Rust trials](results/bf16.csv) · [Poppins §2.2](https://arxiv.org/html/2612.15109v2#S2.SS2) · [DietGPU](https://github.com/facebookresearch/dietgpu)

## Reproduce the study

Run `python build_scorecard.py` from this directory to rebuild the offline pages and both score CSVs from verified receipts using the Python standard library. [Top 5](top5.html) shows the overall leaders and the winner on each individual measurement. [Compression combinations](combinations.html) compares complete treatments and controls. [Interactive results](benchmarks.html#top5) lets you select a program, workload or setting. [Software coverage](software.html) identifies the measured workflow for each product. [Profile scores](results/scores.csv) and [program scores](results/program-scores.csv) retain the underlying values for independent calculations.

The lab has real CLI entry points. The `.zwlab` suffix below helps keep experimental files distinct from future released `.zwz` files. For example, from this package directory on a machine with Rust:

```text
cargo build --locked --release --bin zipwiz-lab
zipwiz-lab --list-configs
zipwiz-lab create path-cdc64k-zstd3-raw-dedup ./versions ./versions.zwlab
zipwiz-lab extract ./versions.zwlab ./restored
```

Invoke the built executable by path (for example `target/release/zipwiz-lab.exe` on Windows) unless it is on PATH. Use a new archive path and a new destination directory. The decoder takes only the archive. It needs no recipe name, dictionary download or original source files.

All 80 recipes also passed a separate-process CLI test. One process created an archive of twelve public Rust source files, an empty file and a Unicode-named file. A fresh process restored it. The entire tree of relative names and SHA-256 digests matched for every recipe. Repeat with `python cli_smoke.py --lab LAB --ripgrep RIPGREP_DIR --out NEW_CSV`. [CLI test results](results/cli-smoke.csv) · [CLI test source](cli_smoke.py)

1. Follow the [fixture recipe](fixtures.md) and [transfer-fixture recipe](validation_fixtures.md). Check the generated manifests against [screen fixtures](results/fixtures.json) and [transfer fixtures](results/transfer-fixtures.json). Both use paths relative to their data roots. Downloaded inputs and generated binaries are kept outside the repository.
2. The exact benchmark Rust sources are in CoreWiz commit `0c55cec`. From this directory build `cargo build --locked --release --bin zipwiz-lab`, run `cargo test --locked --lib`, and compare `zipwiz-lab --list-configs` to [the frozen roster](results/recipes.txt). The reference run used Rust 1.100.1, the Windows GNU x86-64 target, an AMD Ryzen 5 3600, 32 GiB RAM, AMD Balanced power and a Kingston SA2000 NVMe system drive. Library versions are fixed in [Cargo.lock](Cargo.lock). [Matrix host and executable hash](results/matrix-host.json)
3. Use a fresh results directory for each run. Copy the two fixture manifests and the two recipe rosters into it. The example uses `LAB`, `DATA`, `TRANSFER`, `RESULTS`, and `CORE` as placeholders for the executable, roots, results directory and allowed logical CPU. Use the same binary for every lane. Python runners use psutil. The optional chart uses Matplotlib.

```text
python pin.py --core CORE --meta RESULTS/matrix-host.json LAB --root DATA --out RESULTS/screen.csv --rounds 3 --warmups 1 --seed 72061
python analyze.py --results RESULTS
python confirm.py --root DATA --lab LAB --results RESULTS
python analyze.py --results RESULTS --confirmation
```

For the transfer run, pass the comma-joined lines of [transfer-recipes.txt](results/transfer-recipes.txt) to `--configs`; use `--rounds 7 --warmups 1 --seed 44043`, `--root TRANSFER`, `--out RESULTS/transfer.csv` and a fresh host metadata file. Then run `python analyze.py --results RESULTS --transfer`. The output tables include sizes, milliseconds, throughput in original MiB/s and the nondominated settings for that fixture and run. Inspect raw rows for variability or failures. SHA-256 manifests and BLAKE3 archive checks serve different purposes and are recorded separately.

For the scale lane use the [enwik8 fixture recipe](fixtures.md), all recipes, one warmup, three rounds and seed 80527; write `scale.csv` and run `analyze.py --scale`. For the disk lane use the public 7-Zip Extra `7za` executable, Windows bsdtar and the listed OpenZL and LZ4 releases with `rivals.py --help`. The pinned recipe spellings are in the [runner](rivals.py), with all executed configurations in the [run manifest](results/rivals.json). Example:

```text
python rivals.py --root DATA --out RESULTS/rivals.csv --lab LAB --sevenzip 7ZA --openzl OPENZL --lz4 LZ4 --core CORE --rounds 3 --methods zip-store,zip-deflate6,tar.gz-6,tar.lz4-1,tar.zst-3,tar.zst-9,tar.xz-3,7z-lzma2-1,7z-lzma2-5,lab/path-solid-zstd3 --picks RESULTS/rival-picks.json
python rival_summary.py RESULTS/rivals.csv RESULTS/fixtures.json
```

For the transfer fixtures repeat the rival workflow with `--root TRANSFER --out RESULTS/transfer-rivals.csv --picks RESULTS/transfer-rival-picks.json` and methods `zip-deflate6,tar.zst-3,tar.zst-9,7z-lzma2-5,lab/path-solid-zstd3`. Use the transfer manifest for `rival_summary.py`. [Executed configurations and tool hashes](results/transfer-rivals.json)

For the focused numeric probes, use Python blosc2 4.17.0, psutil 7.2.2 and [specialist.py](specialist.py). Pass four `--case ID TYPESIZE FILE` arguments for numeric (16), silesia-sao (28), dwd-hamburg (16) and silesia-dickens (1), in that order, then `--core CORE --out NEW_CSV`. For the Rust comparison build `cargo build --locked --release --bin lane-probe` and use `pin.py --core CORE --meta NEW_JSON LANE_PROBE NUMERIC_FILE DWD_FILE`, redirecting stdout to a fresh CSV. Supply the generated telemetry file first and the Hamburg weather file second to replay the same job order. Run `python probe_summary.py RESULTS` to validate the seven measured repetitions per cell and regenerate both median tables. [Rust probe host](results/lane-probe-host.json) · [Blosc raw receipts](results/specialist-blosc2.csv)

For the filename test, install Python zstandard 0.25.0 and run [header_probe.py](header_probe.py) with the verified `--lab`, its `--expect-lab-sha256`, a fresh `--out` and one `--fixture` for each of tiny-structured, ripgrep, silesia-sao and zstd-releases. For BF16 follow the [standalone experiment recipe](bf16-method.md) and check the [fixture identities](results/bf16-fixtures.json). All focused experiments include their framing overhead. The metadata test records individual byte counts for the wrapper, encoded table and original data tail.

The original study's sealed release qualification and platform gates still apply. The measured host was one Windows desktop. Production compatibility, p95 random reads, peak memory, cold-cache or durable-write performance, multi-core scaling, and native Linux and macOS host throughput require separate tests. The additional Linux executable comparison runs under WSL on this same Windows machine. [Release qualification protocol](../benchmark.md)

# ZipWiz CLI performance

## RAR and other 7-Zip-format restores (after 0.3.1)

**Setup.** The same Ryzen 5 3600 and NVMe SSD as below. Linux runs are Ubuntu in WSL2 on ext4; Windows runs have Defender on. Archives: the curl tree (4,050 files) as solid and non-solid RAR5, and one 384 MiB file. Each figure is the best of 7 runs on Linux, and the median of 3–5 interleaved runs with a 10 s pause between runs on Windows, so Defender is not still scanning the previous output. Every restore matched 7-Zip's own output byte for byte.

| Linux restore | ZipWiz 0.3.1 | ZipWiz now | 7-Zip 26.06 |
|---|---:|---:|---:|
| Solid RAR, 4,050 files | 0.301 s | **0.240 s** | 0.256 s |
| Non-solid RAR, 4,050 files | 0.280 s | **0.253 s** | 0.286 s |
| One 384 MiB file | 0.412 s | 0.232 s | **0.223 s** |

What changed:
- **One large member** is written by 7-Zip straight into the output file ZipWiz opens at the checked path, instead of through a pipe. 7-Zip still opens no path itself. The remaining 7 ms is the listing ZipWiz reads and approves before writing anything.
- **Folders are created while members stream in.** On this file system one `mkdir` takes about 0.47 ms, as long as writing dozens of small files.
- **7-Zip starts once, in parallel.** Checking which formats 7-Zip supports, listing the archive and, for a full restore, starting the decode used to run one after another, and each start costs 30–40 ms on Windows. They now start together with the tool the check will most likely choose. The early decode writes only into a pipe that ZipWiz reads after approving the listing, so nothing reaches the disk before that, and a rejected listing stops it.
- **Name checks are cheaper.** Plain-ASCII names skip Unicode normalization, which gives the same key (a test proves it), and listing records no longer build a hash map each.

**Windows.** Small-file restores did not change: ZipWiz 2.5–2.9 s, 7-Zip 2.6–2.7 s and WinRAR 1.25 s. A test program that only writes the same 4,050 files from memory also needs 2.2–2.4 s, with 1, 8 or 16 threads, from either install folder, and with the work split across processes. WinRAR's `Rar.exe` is signed by its publisher; 7-Zip and ZipWiz are unsigned. [CopyWiz's tests](https://github.com/BatchRouter/CopyWiz/blob/main/FINDINGS.md) trace this gap to how Defender treats the writing program, not to how files are written. Fewer writer threads were also tried. On this Defender machine, one writer restored the 4,050-file RARs about 4% faster than eight (solid 2.72 s against 2.83 s, non-solid 2.70 s against 2.80 s; medians of 7 shuffled runs). On Linux, one writer was 62% slower (0.388 s against 0.239 s). A Windows machine without Defender's per-file cost, such as a Dev Drive, would likely behave like Linux, so ZipWiz keeps eight writers everywhere. Giving 7-Zip the output file directly was slower on Windows (0.45 s against 0.37 s through the pipe), so Windows keeps the pipe. With 7-Zip started in parallel, the 384 MiB file restores in **0.306 s against 7-Zip's 0.316 s** (0.3.1: 0.356 s; medians of 5 interleaved runs).

## ZipWiz 0.2.0

**Setup.** Windows 11, Ryzen 5 3600, NVMe SSD, Defender on.
- **Data:** the same four fixtures as the 0.1.0 study below.
- **Method:** each trial creates a fresh archive and restores it into a fresh folder. Every restored path and byte is checked by SHA-256 against the source.
- **Threading:** each tool uses its default, which is what a user gets, unlike the one-CPU 0.1.0 study.
- **Figures:** medians of 3 shuffled rounds.

ZipWiz Maximum made the smallest archive on every fixture.

| Fixture | ZipWiz Maximum | 7-Zip PPMd o=32, 1 GB | 7-Zip PPMd mx9 | 7-Zip LZMA2 mx9 | tar + zstd -19 --long | WinRAR 5 -m5 -s | ZipWiz Standard |
|---|---:|---:|---:|---:|---:|---:|---:|
| curl, 4,050 files | **1,952,092 B** | 1,998,106 B | 2,038,962 B | 2,266,298 B | 2,361,576 B | 2,691,358 B | 3,154,745 B |
| Nushell, 1,925 files | **2,500,655 B** | 2,544,135 B | 2,544,135 B | 2,679,866 B | 2,715,068 B | 2,964,925 B | 3,268,740 B |
| ripgrep, 212 files | **351,592 B** | 365,484 B | 365,484 B | 418,879 B | 429,351 B | 472,671 B | 550,798 B |
| Hamburg weather, 1 file | **1,063,597 B** | 2,178,808 B | 2,178,808 B | 1,330,333 B | 1,905,609 B | 1,253,692 B | 1,124,203 B |

7-Zip PPMd with `-mqs=on` (sort by type) made curl 1,986,564 B, still 1.7% larger than ZipWiz Maximum.

Create and extract times in seconds:

| Fixture | ZipWiz Maximum | ZipWiz Standard | 7-Zip PPMd o=32 | 7-Zip LZMA2 | tar + zstd | WinRAR |
|---|---|---|---|---|---|---|
| curl | 4.89 / 5.45 | 0.90 / 3.42 | 2.50 / 5.37 | 2.83 / 4.10 | 6.23 / 1.50 | 1.91 / 1.93 |
| Nushell | 3.93 / 3.28 | 0.53 / 1.42 | 1.81 / 3.67 | 1.97 / 2.27 | 4.68 / 0.87 | 1.14 / 1.66 |
| ripgrep | 0.63 / 0.45 | 0.09 / 0.16 | 0.28 / 0.48 | 0.34 / 0.31 | 1.05 / 0.14 | 0.21 / 0.24 |
| Hamburg weather | 0.46 / 0.03 | 0.06 / 0.03 | 1.33 / 1.38 | 1.69 / 0.12 | 2.63 / 0.05 | 0.22 / 0.08 |

How to read the timings:
- **Maximum create** includes ZipWiz's verification decode of every new archive; 7-Zip and WinRAR don't verify by default.
- **Restore** is 2–3× faster than 0.1.0 (curl Standard 7.7 s → 3.3 s), because ZipWiz now decodes once, writes files in parallel and publishes a new destination in one step. The archive format and checks are unchanged.
- **Where 0.2.0 still trails:** WinRAR and tar + zstd restore the large trees faster on this machine. Tests in CopyWiz's [findings](https://github.com/BatchRouter/CopyWiz/blob/main/FINDINGS.md) trace most of the per-file difference to how Windows Defender treats each writing program.

**Every OS.** The [Archive race workflow](../.github/workflows/race.yml) (`scripts/ci_archive_race.py`) repeats the source-tree race on six GitHub-hosted runners: Ubuntu 24.04 x64 and ARM64, macOS 15 ARM64 and Intel, Windows Server 2022 x64 and Windows 11 ARM64. 7-Zip was 26.06 on macOS and Windows and 23.01 on Linux. Sizes are exact; timings are indicative, because the runners are shared virtual machines.

| Runner | Maximum size vs 7-Zip PPMd mx9 (curl / Nushell / ripgrep) | curl restore: ZipWiz Standard vs fastest other |
|---|---|---|
| Windows 2022 x64 | −4.3% / −1.7% / −3.8% | **0.61 s** vs 0.80 s tar + zstd |
| Windows 11 ARM64 | −4.3% / −1.7% / −3.8% | **0.53 s** vs 1.06 s tar + zstd |
| macOS 15 ARM64 | −4.2% / −1.7% / −3.4% | **0.52 s** vs 0.53 s tar + zstd |
| macOS 15 Intel | −4.2% / −1.7% / −3.4% | **1.04 s** vs 1.22 s 7-Zip LZMA2 |
| Ubuntu x64 | −4.2% / −1.7% / −3.4% | 0.13 s vs **0.09 s** tar + zstd |
| Ubuntu ARM64 | −4.2% / −1.7% / −3.4% | 0.12 s vs **0.08 s** tar + zstd |

## ZipWiz 0.1.0 release-candidate study

This product benchmark measures complete archive creation and extraction with the Windows x64 ZipWiz 0.1.0 release candidate. The measured executable was named `zipwiz.exe` and has SHA-256 `61b9cf4c418f5da71ab9ccfbec1d68434f0e955be503a3c598f64f75f739e8dc`. Timings throughout apply to that exact binary and host. The published CLI command is `zwz`. Historic receipt identifiers such as `zipwiz-maximum` retain the measured names. [Raw trials](../evidence/performance.csv) · [Complete comparison medians](../evidence/performance-summary.csv) · [Host and executable hashes](../evidence/performance-host.json)

## Frozen workloads

| Workload | Regular files | Bytes | Role |
|---|---:|---:|---|
| ripgrep 14.1.1 | 212 | 3,025,946 | Development source tree |
| Hamburg weather projection | 1 | 8,414,208 | Development numeric file |
| curl 8.12.1 | 4,050 | 17,582,818 | Held-out source tree |
| Nushell 0.102.0 | 1,925 | 12,196,714 | Held-out source tree |

The three source fixtures are pinned Git snapshots. The inventory excludes the ripgrep `HomebrewFormula` and Nushell completion-test symlinks. The weather projection takes pressure, air temperature, 5 cm temperature and relative humidity from ten-minute observations at Hamburg-Fuhlsbüttel station 01975 for 2010–2019. It stores their original decimal values multiplied by ten, including missing-value sentinels, as four signed little-endian 32-bit integers per record. These exact projected bytes form the single-file fixture. Each input path uses a normalized mtime of 2020-01-01 UTC. [ripgrep source](https://github.com/BurntSushi/ripgrep/tree/4649aa9700619f94cf9c66876e9549d83420e16c) · [curl source](https://github.com/curl/curl/tree/57495c64871d18905a0941db9196ef90bafe9a29) · [Nushell source](https://github.com/nushell/nushell/tree/1aa2ed1947a0b891398558fcf4e4289849cc5a1d) · [DWD Climate Data Center](https://opendata.dwd.de/climate_environment/CDC/observations_germany/climate/10_minutes/air_temperature/) · [DWD CC BY 4.0 terms](https://creativecommons.org/licenses/by/4.0/)

## Profiles and operation boundary

The comparison profiles were fixed before testing the product binary on curl or Nushell.

| Program | Profiles |
|---|---|
| ZipWiz | Quick, Standard and Maximum, all writing native `.zwz` |
| Native 7-Zip Extra | Solid LZMA2 at levels 5 and 9, solid PPMd at level 7, one worker |
| Windows bsdtar | USTAR compressed with Zstandard at levels 3 and 9, one worker |

All commands receive the same named source directory or lone Hamburg filename. The source-tree archives preserve that outer directory name and the original paths inside it. The verification manifest orders the internal relative paths by UTF-8 bytes. Each trial uses a fresh archive and restore location. The ZipWiz extraction command creates its destination. The reference commands start with an empty destination directory. The harness verifies the native `.zwz` signature, directory and file names, byte counts and each restored file’s SHA-256. It checks how many file and directory modification times match the fixed source timestamp, including the archive's outer directory.

Times are subprocess wall times, including startup, ordinary input reads and writes, and implementation-specific archive handling. The archive is hashed between create and restore. The harness leaves the OS page cache in its ordinary state. Independent tree verification and scratch cleanup take place outside the measured commands. The run uses one logical CPU. Each fixture and profile gets one randomized warmup and five interleaved measured rounds with seed 48317. A 60-second subprocess cap is applied separately to create and extract. Receipts retain failed and capped trials, and incomplete measured cells have no ranking median.

Sizes include the complete archive. All settings are unencrypted. Native ZipWiz, 7z and USTAR carry different framing, names, metadata and checksum fields. Filenames and file contents are the common verification contract. This five-round study describes these fixed fixtures and this host. All four fixtures have ASCII member paths. In a separate compatibility smoke test, this Windows bsdtar exited with code `0xc0000005` when archiving a Unicode filename under either USTAR or PAX. [Libarchive Windows filename issue](https://github.com/libarchive/libarchive/issues/2092)

## Results

The Windows 11 Ryzen 5 3600 host completed **192** scheduled attempts on logical CPU 2. **191** restored every file path, directory, byte and checked timestamp exactly. Curl Maximum wrote the same archive SHA-256 in all six attempts. One measured extraction exceeded 60 seconds, so the complete timing summary omits that cell's medians. The other **31** cells each have five measured restores. Build processes were active on the host, especially in the early rounds.

| Workload | ZipWiz Quick | ZipWiz Standard | ZipWiz Maximum | 7-Zip LZMA2-9 | Smallest tested archive |
|---|---:|---:|---:|---:|---|
| ripgrep | 595,389 B | 550,798 B | 410,882 B | 418,879 B | 7-Zip PPMd-7, 360,369 B |
| Hamburg weather | 2,904,849 B | 1,123,645 B | 1,063,501 B | 1,330,304 B | ZipWiz Maximum, 1,063,501 B |
| curl | 3,550,034 B | 3,154,745 B | 2,227,306 B | 2,266,298 B | 7-Zip PPMd-7, 2,097,432 B |
| Nushell | 3,459,246 B | 3,268,740 B | 2,646,702 B | 2,679,866 B | 7-Zip PPMd-7, 2,609,769 B |

On the Hamburg projection, **Standard** wrote **1,123,645 B** in **62 ms** and restored it in **64 ms**. **Maximum** wrote **1,063,501 B** in **576 ms** and restored it in **57 ms**. The complete Maximum archive was **20.1% smaller** than 7-Zip LZMA2-9 on this file. That 7-Zip profile took **3,377 ms** to create and **103 ms** to restore. The tar.zst level-3 archive took **95 ms** to create and **29 ms** to restore, with a size of **2,978,589 B**.

On the three source snapshots, **Maximum** produced archives **1.2–1.9% smaller** than 7-Zip LZMA2-9. **7-Zip PPMd-7** produced the smallest source archive on all three. Every complete ZipWiz source-tree restore median was slower than the corresponding tar.zst and 7-Zip restore medians on this host. For example, on Nushell, ZipWiz Maximum created its 2,646,702 B archive in **4.52 s** and restored it in **11.50 s**. The 7-Zip LZMA2-9 times were **3.38 s** and **1.85 s**, and PPMd-7 took **1.49 s** and **3.17 s**. [Trial receipts](../evidence/performance.csv) · [All measured medians](../evidence/performance-summary.csv) · [Fixture pins](../evidence/performance-fixtures.json)

A later Windows GNU x64 release candidate at SHA-256 `97012b2822c5976bda4db24e167cacf24246dae9c18a615e2d242a135b9268ed` reproduced all twelve native archive lengths and SHA-256 digests and restored matching paths, bytes, and modification times. The performance medians come from the earlier timed executable. [GNU candidate archive identity](../evidence/performance-rc-identity.json)

The Windows MSVC x64 CI package for PR run 49039912937 also reproduced all twelve archives and restores with the renamed `zwz.exe`. The identity check matched the downloaded CI package to its protected Defender scan receipt before extracting the executable. [MSVC CI archive identity](../evidence/performance-ci-identity.json) · [Windows packaging and scan job](https://github.com/BatchRouter/ZipWiz/actions/runs/49039912937/job/150844265178)

The public `v0.1.0` Windows MSVC x64 CLI also reproduced all twelve archive sizes and SHA-256 digests and restored matching paths, file bytes, and modification times. The downloaded ZIP matched the published `SHA256SUMS` and the package scanned by Defender in the tagged build. Its `zwz.exe` has SHA-256 `a65f685b751ac3d6b67ed2488746e2a074756f0ab34c3fc24fe4969e32c1a0fe`. The timing medians above come from the earlier timed executable. [Public release archive identity](../evidence/performance-final-identity.json) · [ZipWiz v0.1.0 release](https://github.com/BatchRouter/ZipWiz/releases/tag/v0.1.0) · [Tagged packaging and scan job](https://github.com/BatchRouter/ZipWiz/actions/runs/49043101023/job/150853958448)

The trial receipt was produced on Windows with CRLF line endings and SHA-256 `dc2dbd26d278992ed066bec93213c15ac54b767489fa26f3353ff909d5a2f406`. The `v0.1.0` source tag contains the identical CSV records with LF line endings and SHA-256 `9a73a4ec7dd7712522970527a38b9223b589230503289c0f3f2aa55c27fd5233`. The archive-identity harness accepts those two representations and records the exact input digest. The original Windows digest remains the canonical receipt anchor. [Tagged trial CSV](https://github.com/BatchRouter/ZipWiz/blob/v0.1.0/evidence/performance.csv)

## Reproduce

From the repository root, use Python 3.12 with `psutil`, the Windows `zwz.exe`, native 7-Zip Extra and Windows `tar.exe`. Set `$work` to an existing disposable directory. Place the product binary and 7-Zip executable at the paths supplied below. The benchmark invokes the normal commands `zwz create ARCHIVE INPUT --preset standard` and `zwz extract ARCHIVE DESTINATION`.

```powershell
python -B scripts/benchmark_fixtures.py "$work/data" --manifest "$work/manifest.json"
python -B scripts/benchmark.py `
  --zwz "$zwzExe" --sevenzip "$sevenZipExe" --tar "$env:SystemRoot/System32/tar.exe" `
  --fixtures "$work/data" --manifest "$work/manifest.json" `
  --out "$work/performance" --core 2 --build-label "$buildLabel"
```

The fixture script verifies source sizes and digests, plus the Git identity inside each source archive. It can reuse a pinned local download cache through `--cache`. The timing script verifies the fresh fixture inventory before measuring and records the executable names, versions, binary SHA-256 digests and command templates. Pass `--expect-zwz-sha256` to require an exact executable. To repeat the historic timings on the measured binary, pass its `zipwiz.exe` path and measured SHA-256 to these same options. [Fixture generator](../scripts/benchmark_fixtures.py) · [Timing harness](../scripts/benchmark.py)

To check a final Windows package's executable against the measured candidate, compare all three native presets on all four sources. The identity harness checks the full archive SHA-256 and length against the timed receipt, then verifies every restored directory, filename, file byte and timestamp. This check records archive identity and uses a separate 180-second cap. [Final-binary identity harness](../scripts/benchmark_compare.py)

```powershell
python -B scripts/benchmark_compare.py `
  --final-zwz "$finalExe" --expect-final-sha256 "$finalSha256" `
  --build-label "$finalBuildLabel" `
  --measured-receipt "evidence/performance.csv" --measured-host "evidence/performance-host.json" `
  --fixtures "$work/data" --manifest "$work/manifest.json" `
  --out "$work/performance-final-identity.json" --core 2
```

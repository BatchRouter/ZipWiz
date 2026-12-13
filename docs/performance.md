# ZipWiz CLI performance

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

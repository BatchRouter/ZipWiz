# ZipWiz CLI performance

This product benchmark measures the release CLI creating and extracting complete archives on Windows. The method is separate from the CoreWiz compression-kernel and research-archive experiments. Those measurements belong to different binaries and timing boundaries.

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

## Reproduce

From the repository root, use Python 3.12 with `psutil`, the released ZipWiz Windows CLI, native 7-Zip Extra and Windows `tar.exe`. Set `$work` to an existing disposable directory. Place the exact product binary and 7-Zip executables at the paths supplied below.

```powershell
python -B scripts/benchmark_fixtures.py "$work/data" --manifest "$work/manifest.json"
python -B scripts/benchmark.py `
  --zipwiz "$zipwizExe" --sevenzip "$sevenZipExe" --tar "$env:SystemRoot/System32/tar.exe" `
  --fixtures "$work/data" --manifest "$work/manifest.json" `
  --out "$work/performance" --core 2 --build-label "$buildLabel"
```

The fixture script verifies source sizes and digests, plus the Git identity inside each source archive. It can reuse a pinned local download cache through `--cache`. The timing script verifies the fresh fixture inventory before measuring and records the executable names, versions, binary SHA-256 digests and command templates. Pass `--expect-zipwiz-sha256` to require the exact measured binary. [Fixture generator](../scripts/benchmark_fixtures.py) · [Timing harness](../scripts/benchmark.py)

To check a final Windows package's executable against the measured candidate, compare all three native presets on all four sources. The identity harness checks the full archive SHA-256 and length against the timed receipt, then verifies every restored directory, filename, file byte and timestamp. This check records archive identity and uses a separate 180-second cap. [Final-binary identity harness](../scripts/benchmark_compare.py)

```powershell
python -B scripts/benchmark_compare.py `
  --final-zipwiz "$finalExe" --expect-final-sha256 "$finalSha256" `
  --measured-receipt "$work/performance.csv" --measured-host "$work/performance-host.json" `
  --fixtures "$work/data" --manifest "$work/manifest.json" `
  --out "$work/performance-final-identity.json" --core 2
```

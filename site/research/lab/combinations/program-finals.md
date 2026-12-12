# Windows program finals

Seven native console programs created archives and restored the same public input trees. Each measured cell uses a fixed program, compression setting and fixture. The three fixtures were run in order, starting with ripgrep, followed by Silesia Dickens and DWD Hamburg.

| Program | Fixed settings |
| --- | --- |
| 7-Zip 26.06 | ZIP Deflate 5 and solid 7z LZMA2 5 |
| WinRAR 7.23 trial console | RAR5 normal and solid best with a 32 MiB dictionary |
| NanaZip 7.0.1882.0 | ZIP Deflate 5 and solid 7z LZMA2 5 |
| Bandizip 8.0 Standard console | ZIP level 5 and 7z LZMA2 level 5 |
| Windows bsdtar 3.8.9 | ustar with Zstandard 3 or 9 |
| ZipWiz lab | Path-ordered solid Zstandard 3 or 8 |
| Temurin JDK jar 21.0.13.1 | JAR defaults with manifest generation disabled |

The runner uses the package and executable pins from the earlier archive lanes. The Bandizip console came from the signed standard payload. WinRAR uses the signed vendor RAR trial console and checks the package, executable and licence hashes before running. The ZipWiz entry is the frozen lab executable. [Desktop program identities](desktop-profiles.md), [WinRAR provenance](rar-profiles.md), [Windows archive profiles](archive-profiles.md)

## Method

Each combination gets one warm-up and two measured trials on logical CPU 10. The runner resets the same fixed seed for each fixture and shuffles the profiles each round. Every console subprocess starts with Windows `CREATE_NO_WINDOW`. Packing and restoring use fresh paths. Wall time includes process startup, native filesystem reads and output writes. The operating system manages its caches throughout. Other tasks can share the OS cache, volume I/O and memory subsystem.

The runner checks each output archive's format signature. After each native restore it compares every regular file's relative path, byte count and SHA-256 with the input manifest. Hashing and this final comparison are outside the timed interval. The summary uses both measured trials only when the warm-up and both restores verify. It includes the observed timing range. File metadata and directory-record overhead follow the recorded settings for each format.

All 117 trials verified, including 39 warm-ups and 78 measured trials. Each fixture has a complete set of 13 profile medians. Recalculation from the raw trials confirmed the medians and ranges, and each profile wrote the same byte count on all three trials of each fixture.

| Fixture | Regular files | Input bytes | Receipts |
| --- | ---: | ---: | --- |
| ripgrep | 212 | 3,025,946 | [Trials](results/program-finals-ripgrep.csv), [medians](results/program-finals-ripgrep-summary.csv), [commands and provenance](results/program-finals-ripgrep-host.json) |
| Silesia Dickens | 1 | 10,192,446 | [Trials](results/program-finals-silesia-dickens.csv), [medians](results/program-finals-silesia-dickens-summary.csv), [commands and provenance](results/program-finals-silesia-dickens-host.json) |
| DWD Hamburg | 1 | 8,414,208 | [Trials](results/program-finals-dwd-hamburg.csv), [medians](results/program-finals-dwd-hamburg-summary.csv), [commands and provenance](results/program-finals-dwd-hamburg-host.json) |

## Reproduce

Use the pinned executables and original fixture manifests listed in the host receipts. The scratch and results folders should exist before running. `--case ripgrep` runs just the first fixture.

```powershell
python research/zipwiz/combinations/program_finals.py `
  --input $developmentData research/zipwiz/combinations/results/fixtures.json `
  --input $transferData research/zipwiz/combinations/results/transfer-fixtures.json `
  --tools $desktopVendorTools --rar $rarExecutable --rar-package $rarVendorPackage `
  --sevenzip $sevenZipExecutable --lab $frozenLabExecutable `
  --scratch $scratch --results $newResultsFolder --core 10
```

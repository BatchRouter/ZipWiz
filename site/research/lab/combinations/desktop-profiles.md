# Desktop archiver command-line comparison

This compares native creation and full restore on the same three verified trees. Ripgrep contains 212 files and 3,025,946 bytes. DWD Hamburg contains one 8,414,208-byte file. Silesia Dickens contains one 10,192,446-byte file. The benchmarks use original filenames and bytes from the [development](results/fixtures.json) and [transfer](results/transfer-fixtures.json) manifests.

| Product or component | What ran | Profiles |
| --- | --- | --- |
| Bandizip 8.0 Standard | Vendor `bz.x64.exe` and its bundled Ark libraries | ZIP level 5, one requested thread |
| NanaZip 7.0.1882.0 | Upstream x64 `NanaZip.Universal.Console.exe` and its own libraries | ZIP Deflate level 5, solid 7z LZMA2 level 5 |
| PeaZip 11.5.0 | Its native `pea.exe` 1.35 kernel in hidden command-line mode | PEA with PCOMPRESS2 and per-object CRC32 |
| Windows File Explorer | `Shell.Application` compressed-folder namespace with in-process `zipfldr.dll` | Shell ZIP defaults |
| PowerShell Archive | Windows PowerShell 5.1 and Windows' own Microsoft.PowerShell.Archive 1.0.1.0 module | `Compress-Archive -CompressionLevel Optimal` and `Expand-Archive` |
| JDK jar | Eclipse Temurin `jar.exe` 21.0.13.1 with the bundled JVM | Default Deflate, manifest generation disabled |
| 7-Zip anchor | Standalone official `7za.exe` 26.06 x64 | ZIP Deflate level 5 |
| ZipWiz anchor | Frozen ZipWiz lab binary | `path-solid-zstd3` |

NanaZip is a published 7-Zip derivative with its own distribution. PeaZip's row measures the native PEA format used by one of its backends. PEA stores qualified path names, so input directory lengths can affect archive size. [NanaZip release](https://github.com/M2Team/NanaZip/releases/tag/7.0.1882.0), [PeaZip release](https://github.com/peazip/PeaZip/releases/tag/11.5.0), [PEA kernel manual](https://peazip.github.io/pea_help.pdf)

Bandizip 8.0 discontinued the portable edition. Windows `tar.exe` extracted the original vendor package into temporary storage with its vendor libraries and data. The package and console binary passed Authenticode validation under the same Bandisoft certificate. The benchmark invoked the extracted console only. The stable download identifies the package as 8.0, and the console banner includes `Beta`. [Bandizip release history](https://www.bandisoft.com/bandizip/history/), [command documentation](https://www.bandisoft.com/bandizip/help/parameter/)

The upstream NanaZip and PeaZip packages matched their published GitHub asset digests. The extracted console and PEA executables report `NotSigned`. Temurin's complete ZIP matched the Adoptium checksum and its `jar.exe` passed Authenticode validation. [Temurin release](https://github.com/adoptium/temurin21-binaries/releases/tag/jdk-21.0.13.1%2B2), [JDK jar options](https://docs.oracle.com/en/java/javase/21/docs/specs/man/jar.html)

The Explorer workflow uses Windows shell COM automation. It seeds an empty ZIP, calls `CopyHere` and polls the central directory or the extracted files for completion. Extraction checks that the expected count and bytes are readable after writers release their file handles. The packing process confirmed `zipfldr.dll` was loaded in-process. Timings cover the command-driven shell operation, including PowerShell startup and polling. PowerShell Archive uses the separate .NET-backed cmdlets. [Microsoft Shell `CopyHere` documentation](https://learn.microsoft.com/en-us/windows/win32/shell/folder-copyhere), [PowerShell Archive documentation](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.archive/)

Windows showed a native compressed-folder error during the targeted Explorer replay. `CopyHere` can display dialogs despite silent flags and provides no completion notification. The unattended runner now excludes this profile. `--interactive-explorer` enables it and retains isolated copies of inputs and destinations for attended cleanup after shell activity finishes. These changes were checked without launching Explorer again. [Microsoft Shell `CopyHere` documentation](https://learn.microsoft.com/en-us/windows/win32/shell/folder-copyhere)

**WinZip remains unmeasured.** Its official Command Line Add-On contains `WZZIP` and `WZUNZIP` and requires WinZip 17 or later. The vendor offers an evaluation installation and distinguishes it from registered operation. We found no official portable distribution of the product plus add-on under the run's no-install constraint. [WinZip evaluation](https://kb.winzip.com/hc/en-us/articles/55548954574484-Is-there-a-free-version-of-WinZip), [command-line add-on requirements](https://www.winzip.com/en/download/command-line/)

## Method and receipts

The runner pins itself and its tools to logical CPU 10 on the Windows host. It shuffles the cases and profiles in each round with a recorded seed and collects one unscored warm-up plus two measurements per cell. Each pair gets fresh archive and restore locations. Timers include starting the native subprocess, reading input and writing output. After restore, the runner compares every regular file's relative path, byte count and SHA-256 with the input manifest. Hashing and this final comparison are outside the timed interval. The operating system manages its caches throughout. Other matrix lanes can contend for shared resources.

[Raw trials](results/desktop-profiles.csv), [verified medians](results/desktop-profiles-summary.csv), [commands, hashes and host receipt](results/desktop-profiles-host.json)

## Results

The main run recorded 81 trials, 79 exact restores and 25 complete cells. PowerShell Archive timed out while packing ripgrep in one trial. The Explorer ZIP completion check timed out for Dickens in one trial. The raw receipt retains both failures. The main medians require a verified warm-up and both verified measurements, so these two cells are absent from that summary.

The targeted replay verified all three PowerShell Archive ripgrep trials. The Explorer Dickens warm-up verified and both timed pack calls exited with errors. Its Dickens median remains unavailable. The replay has its own timings and leaves the main medians intact. [Replay trials](results/desktop-profiles-replay/desktop-profiles.csv), [replay medians](results/desktop-profiles-replay/desktop-profiles-summary.csv), [replay host and commands](results/desktop-profiles-replay/desktop-profiles-host.json)

NanaZip and 7-Zip produced byte-identical ZIP files on all three fixtures across all rounds at the matched Deflate setting. The separate NanaZip and 7-Zip timings measure their published console packages.

| Ripgrep profile | Archive bytes | Pack median (ms) | Restore median (ms) |
| --- | ---: | ---: | ---: |
| Bandizip ZIP | 672,081 | 151.841 | 308.726 |
| NanaZip ZIP | 661,042 | 655.198 | 430.070 |
| NanaZip solid 7z | 429,687 | 1,030.977 | 332.632 |
| PeaZip native PEA | 666,221 | 1,147.140 | 1,218.598 |
| Windows Shell ZIP | 664,182 | 2,358.499 | 3,932.677 |
| Temurin JAR | 667,128 | 871.445 | 845.177 |
| 7-Zip ZIP | 661,042 | 434.593 | 342.177 |
| ZipWiz `path-solid-zstd3` | 555,121 | 119.726 | 235.127 |

## Reproduce the run

Fetch the exact original packages in the host receipt and unpack them under the scratch tools folder. The runner checks the stored package and executable SHA-256 values before running them. The 7-Zip and ZipWiz executables use the same hashes as the other native archive lanes. For Bandizip, extract the package passively with `tar.exe -xf` into the scratch `bandizip8` folder.

```powershell
python research/zipwiz/combinations/desktop_profiles.py `
  --input $developmentData research/zipwiz/combinations/results/fixtures.json `
  --input $transferData research/zipwiz/combinations/results/transfer-fixtures.json `
  --tools $scratchVendorTools --results $newResultsFolder `
  --sevenzip $sevenZipExecutable --lab $frozenLabExecutable --core 10
```

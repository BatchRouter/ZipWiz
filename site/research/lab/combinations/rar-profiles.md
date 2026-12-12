# WinRAR 7.23 filesystem comparison

This comparison uses the RARLAB WinRAR distribution's signed Windows `Rar.exe` to create and extract native RAR5 archives. The run pairs it with 7-Zip and the frozen ZipWiz lab binary on the same fixtures, host and affinity. WinRAR's console binary produces the RAR profiles, and 7-Zip produces the ZIP profile. [Official WinRAR download](https://www.rarlab.com/download.htm) · [7-Zip download](https://www.7-zip.org/download.html)

| Profile ID | Tool and format | Create settings beyond the common flags |
| --- | --- | --- |
| `rar5-fast` | WinRAR 7.23 RAR5 | `-m1`, non-solid |
| `rar5-normal` | WinRAR 7.23 RAR5 | `-m3`, non-solid |
| `rar5-solid-best` | WinRAR 7.23 RAR5 | `-m5 -s -md32m`, solid with a 32 MiB dictionary |
| `7z-lzma2-5` | 7-Zip 26.06 7z | `-t7z -m0=LZMA2 -mx=5 -ms=on`, solid |
| `7z-zip-deflate5` | 7-Zip 26.06 ZIP | `-tzip -m0=Deflate -mx=5` |
| `lab/path-solid-zstd3` | ZipWiz lab archive | One path-ordered solid Zstandard level 3 stream |

The non-solid and solid RAR profiles are separate results. The solid profiles permit history sharing across file boundaries. All profiles use the same regular-file input paths and bytes. RAR omits directory records with `-ed` and creates their parent directories during extraction. The fixture normalizes file and directory modification times. On creation, both stock tools store mtime and omit access and creation times. The lab records paths and contents and supports verification by regular-file path, size and SHA-256.

## Measurements

The AMD Ryzen 5 3600 run used logical CPU 4 for the caller and its children. The stock archivers used one thread on creation and extraction. Other benchmark jobs were reported on logical CPUs 2 and 8 at launch. The jobs shared memory, filesystem caches and disk. Each fixture was measured in one warmup and two timed rounds, with a seeded shuffle of profile order within each round. Ripgrep ran first. Every sample used a new archive and extraction directory. The timers cover process startup, reading, writing and the program's own verification. The subsequent archive header check, SHA-256 verification and temporary directory cleanup are outside those timers. The two measured rounds give descriptive medians and ranges on this host. [Windows process affinity inheritance](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-setprocessaffinitymask)

[Rounds and archive digests](results/rar-profiles.csv) · [Per-fixture measurements](results/rar-profiles-summary.csv) · [Tool hashes, arguments and affinity](results/rar-profiles-host.json)

All six profiles completed all 11 fixtures. Every one of the 198 warmup and timed restores passed path, byte length and SHA-256 verification. Each of the 66 fixture/profile pairs produced the same archive SHA-256 across its three runs.

The 100,000,000-byte enwik8 file gives the following filesystem results. A solid mode can change the matching history across multiple files. For this single-file workload the difference between the two RAR profiles also reflects their level and dictionary settings.

| Profile | Archive bytes | Median create seconds | Median restore seconds |
| --- | ---: | ---: | ---: |
| WinRAR RAR5 fast | 35,251,865 | 2.254 | 0.766 |
| WinRAR RAR5 normal | 28,649,916 | 37.487 | 1.018 |
| WinRAR RAR5 solid best | 27,351,316 | 67.180 | 1.031 |
| 7-Zip solid LZMA2-5 | 25,399,882 | 132.462 | 1.052 |
| 7-Zip ZIP Deflate-5 | 35,194,836 | 21.938 | 0.994 |
| ZipWiz lab solid Zstandard-3 | 35,419,538 | 1.276 | 0.561 |

## Tool provenance and reproduction

The run used the vendor's 40-day evaluation distribution. The standard installation locations, PATH and WinRAR registry settings checked before preparation did not show an existing installation or trial. The native CLI reported `RAR 7.23 x64` and `Trial version`. After standalone `7za.exe` declined the RAR self-extracting package, Windows `tar.exe` read the installer as an archive and extracted it into a private temporary directory with its original license. The native CLI ran from that directory without shell integration. The repository records the original download links and hashes. [WinRAR license](https://www.rarlab.com/license.htm)

Both the [original installer](https://www.rarlab.com/rar/winrar-x64-723.exe) and its extracted `Rar.exe` passed Windows Authenticode validation with signer `win.rar GmbH`. The host receipt records the signer and certificate thumbprint, original package, CLI, license file, 7-Zip and lab SHA-256 values.

After obtaining the eligible vendor package, the pinned tools, and the [screen](fixtures.md), [transfer](validation_fixtures.md) and [scale](fixtures.md#single-file-scale-control) fixture roots, run [rar_profiles.py](rar_profiles.py) under Python 3.12 with `psutil`. The three fixture roots and their external manifests are repeatable `--input` pairs. Example PowerShell invocation with paths already assigned to the named variables.

```powershell
python -B research/zipwiz/combinations/rar_profiles.py `
  --input "$screenData" "$screenManifest" `
  --input "$transferData" "$transferManifest" `
  --input "$scaleData" "$scaleManifest" `
  --out "$scratchRoot/rar-profiles.csv" --scratch "$scratchRoot" `
  --installer "$winRarInstaller" --rar "$rarExecutable" --sevenzip "$sevenZipExecutable" `
  --lab "$zipWizLabExecutable" --core 4 --rounds 2
```

The runner validates the source tree against each manifest, verifies format signatures and checks every restored path, byte length and SHA-256. It publishes only complete fixture blocks in both CSVs.

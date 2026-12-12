# Stock streaming compressor profiles

The sweep compares 20 command-line profiles using the official Windows x64 release binaries for Zstandard 1.6.0, LZ4 1.11.1 and Brotli 1.2.1. It covers the same eight development fixtures, both public transfer fixtures, and the 100,000,000-byte enwik8 file. [Zstandard release](https://github.com/meta/zstd/releases/tag/v1.6.0) · [LZ4 release](https://github.com/lz4/lz4/releases/tag/v1.11.1) · [Brotli release](https://github.com/google/brotli/releases/tag/v1.2.1)

| Program | Profiles |
|---|---|
| Zstandard | Fast accelerations 1 and 4, levels 1, 3, 6, 9 and 15, level 3 with long-distance matching and window log 27, level 1 with one worker and separate I/O |
| LZ4 | Fast acceleration 4, level 1, HC levels 3, 9 and 12, level 1 with linked blocks |
| Brotli | Quality 0, 1, 4, 6 and 9 |

Zstandard and LZ4 use each program's `--single-thread` mode except the explicit Zstandard `-T1` profile. Zstandard decode has a 256 MiB decoder memory limit. Brotli uses its ordinary window policy and a single worker. File data stays in the source directory. The programs read a file and write an explicit fresh output path under a disposable workspace. [Zstandard options](https://github.com/meta/zstd/blob/v1.6.0/programs/zstd.1.md) · [LZ4 options](https://github.com/lz4/lz4/blob/v1.11.1/programs/lz4.1.md) · [Brotli CLI](https://github.com/google/brotli/blob/v1.2.1/c/tools/brotli.c)

## What the receipt measures

- Each single-file fixture is fed as its original byte stream. Its filename is outside the compressed stream.
- Each multi-file fixture is fed as one PAX TAR. It contains the original regular-file paths in UTF-8 byte order and the original file bytes, with mtime set to 2020-01-01 UTC, numeric owner and group 0, blank owner and group names, and mode `0644`. Directory paths are implicit in the member paths. The harness independently verifies the tree manifest and the TAR members before timing.
- All profiles for a fixture receive the same stream. Encoded byte counts include the complete emitted native stream, with compressed TAR headers and padding where applicable. Throughput divides original regular-file bytes by the measured wall time. The 190,686-byte tiny-file tree, for example, feeds an 890,880-byte TAR stream.
- Timings include process startup and file I/O. Common TAR creation, hashing, verification, and TAR extraction are outside the timers. The harness hashes the encoded file before decoding it and leaves filesystem caches in their normal state. The restored stream is checked by exact length and SHA-256 after every successful decode.
- Each profile and fixture pair is attempted in one randomized warmup and three measured rounds with seed 69109. A separate 45-second cap applies to each encode and decode subprocess. A timed-out or failed sample is retained in the raw CSV and its measured cell is omitted from complete-cell rankings.
- The harness is affinitized to Windows logical CPU 2. A separate native archive sweep ran on logical CPU 8 and could share storage, cache and thermal capacity. Fast samples include Windows process overhead and can move under different I/O conditions.

The raw receipt carries every command template, fixture tree hash, exact stream hash and encoded file hash. The host receipt records release archive and executable hashes, binary versions and affinity. [Raw trials](results/stock-profiles.csv) · [Medians by fixture and profile](results/stock-profiles-summary.csv) · [Host and commands](results/stock-profiles-host.json) · [Input stream identities](results/stock-profiles-inputs.json)

## Results

The harness attempted all **880 trials** and verified **877 exact restores**. There were **218 complete profile and fixture cells** with three measured restores each. On enwik8, Brotli quality 9 exceeded the cap in warmup and measured round 3, and Zstandard level 15 exceeded it in measured round 2. Each had two successful measured trials with identical encoded bytes. Their **28,887,786-byte** and **29,439,927-byte** streams remain in the raw receipt. The two cells fall outside the complete-cell median comparisons.

Selected complete results for the same 100,000,000-byte enwik8 input:

| Profile | Encoded bytes | Median encode | Median decode |
|---|---:|---:|---:|
| LZ4 level 1 | 57,004,012 | 433 ms | 247 ms |
| Zstandard level 1 | 40,664,252 | 499 ms | 397 ms |
| Zstandard level 3 | 35,576,012 | 886 ms | 392 ms |
| Zstandard level 9 | 31,085,068 | 3,905 ms | 349 ms |
| Brotli quality 6 | 30,969,374 | 4,000 ms | 429 ms |

With the same Zstandard level 3, the long-window profile cut the `versions` TAR stream from **11,173,035 B to 2,540,761 B**, and the `zstd-releases` TAR from **6,729,657 B to 2,353,806 B**. It saved under 1% on enwik8 and made the tiny-file TAR slightly larger. These paired results show how much depends on the distribution of long-distance repeats.

## Reproduce

Prepare the [development cases](fixtures.md), [public transfer cases](validation_fixtures.md), and [enwik8 source](scale_fixture.py). Run with Python 3.12 and psutil 7.2.2. Save the three official release ZIPs in a disposable directory using the asset names below. [Zstandard ZIP](https://github.com/meta/zstd/releases/download/v1.6.0/zstd-v1.6.0-win64.zip) · [LZ4 ZIP](https://github.com/lz4/lz4/releases/download/v1.11.1/lz4_win64_v1_11_1.zip) · [Brotli ZIP](https://github.com/google/brotli/releases/download/v1.2.1/brotli-x64-windows-static.zip)

```powershell
python research/zipwiz/combinations/stock_profiles.py `
  --asset-dir "$assetDir" `
  --fixtures "$development/data" "$development/manifest.json" `
  --fixtures "$transfer/data" "$transfer/manifest.json" `
  --fixtures "$scale/data" "$scale/manifest.json" `
  --output "$results/stock-profiles" --core 2
```

The [harness](stock_profiles.py) checks each release ZIP against the pinned upstream SHA-256, extracts the executable into a disposable workspace, and queries its version. The output prefix must be new so a run cannot overwrite a prior receipt.

# Linux native compression programs

The Linux stream lane compares Linux command-line programs on the same input bytes, with deterministic TAR metadata for the multi-file case. The results answer how much data each selected command writes, and how long it takes to encode and decode that workload under the conditions below.

| Workload | Source bytes | Bytes passed to each tool | Stream SHA-256 |
| --- | ---: | ---: | --- |
| ripgrep source tree | 3,025,946 | 3,205,120 | `c9ee242131c48d172aa17fbfbc81023c01dfc0daa2ddd5d67d045338981b728f` |
| DWD Hamburg station readings | 8,414,208 | 8,414,208 | `ce43c003b634e4d1d11a52631735d8f3ab2680001434d7de43f88c98079b7f5d` |
| Dickens, from the Silesia corpus | 10,192,446 | 10,192,446 | `b24c37886142e11d0ee687db6ab06f936207aa7f2ea1fd1d9a36763c7a507e6a` |

The ripgrep stream is the same normalized PAX TAR as in the Windows stock CLI lane. That means UTF-8 filenames in manifest order, file mode `0644`, owner and group IDs `0`, empty owner names, a fixed 2020-01-01 UTC timestamp and no explicit directory entries. The Hamburg station readings and Dickens text use their exact single-file bytes. Each source file, tree fingerprint, input stream, and restored stream was verified independently. [Development fixtures](fixtures.md) · [DWD transfer fixture](validation_fixtures.md) · [Windows stock stream fingerprints](results/stock-profiles-inputs.json)

## Timing and identity

- Ubuntu 24.04 on WSL2, native Linux ext4, guest logical CPU 0 on an AMD Ryzen 5 3600. The guest reports CPU 1 as its SMT sibling. The Windows host remained shared. No physical core was reserved.
- One shuffled warmup and two shuffled measured rounds per input and profile, seed 69109. Each encode and decode had a 45-second cap. Time includes subprocess startup and writing the complete output file with a warm filesystem cache. It excludes preparing input TARs, verification and durable flush. CLI profiles with their own threading flag explicitly use one worker where available. Helper threads, if required by the implementation, share the pinned logical CPU.
- Every decode must reproduce every byte of the canonical input. Result sizes include the full compressed output, including any mandatory framing and checksums. The summary throughput divides original source bytes by wall time, consistent with the Windows stock lane. Compare Linux timings within this lane. Platform and executable versions differ from Windows.
- Zopfli uses one iteration, and GNU gzip is its decoder. An AdvanceCOMP trial includes producing a gzip stream and recompressing it with `advdef -2`, which uses libdeflate. The separate libdeflate CLI invokes libdeflate directly. Pixz TAR indexing is disabled so that its payload remains a single opaque input stream. Distinct executables can share a codec or output format. Compression levels have program-specific meanings. Each row represents one selected configuration.
- The APT executables and their extra runtime libraries were downloaded and extracted into a temporary prefix. Package and executable fingerprints, upstream links, version output and every invocation are recorded in the host and raw receipts. The bench writes to a Linux temporary directory. [Ubuntu package archive](https://packages.ubuntu.com/) · [Raw samples](results/linux-streams.csv) · [Medians](results/linux-streams-summary.csv) · [Tool and host receipts](results/linux-streams-host.json) · [Verified input receipts](results/linux-streams-inputs.json) · [Round-trip and reproducibility checks](results/linux-streams-checks.json)

## Results

The APT run measured 23 programs and 25 profiles. Of 225 timed trials, 223 restored the input exactly, and every observed encoded hash was stable for its fixture and profile. Zopfli on the Hamburg readings exceeded the 45-second encode cap in both measured rounds, so 74 of the 75 profile and workload pairs have reported medians.

| Workload | Smallest completed profile | Encoded bytes | Median encode | Median decode |
| --- | --- | ---: | ---: | ---: |
| ripgrep | LZMA SDK, 8 MiB dictionary | 417,323 | 3,920.2 ms | 106.1 ms |
| Hamburg | XZ level 6 | 1,334,188 | 9,110.7 ms | 265.9 ms |
| Dickens | RZIP level 6 | 2,783,774 | 3,102.9 ms | 1,469.0 ms |

The Apple LZFSE reference executable came from Ubuntu package `lzfse 1.0-1`. On Hamburg it produced 2,646,306 bytes in 146.8 ms and decoded in 30.4 ms. Zstd level 6 produced 2,658,984 bytes in 425.6 ms and decoded in 55.0 ms on that stream. LZFSE used more bytes than Zstd level 6 on both ripgrep and Dickens. [Apple LZFSE source](https://github.com/lzfse/lzfse) · [Ubuntu LZFSE package](https://packages.ubuntu.com/noble/lzfse) · [All measured medians](results/linux-streams-summary.csv)

## Source-built programs

A separate run covers upstream Snzip v1.0.5 and the LZHAM `v1_0_stable1` reference test executable. Both were built in the same disposable prefix with release settings, pinned source archives and separate binary fingerprints. Snzip uses stdin because it recognizes `.raw` as one of its compressed-file suffixes. LZHAM uses an 8 MiB dictionary, level 2 and zero helper threads. Zstd level 6 and LZ4 level 1 were repeated as anchors in the same randomized block. Compare wall times within the same block. [Snzip source](https://github.com/kubo/snzip/releases/tag/v1.0.5) · [LZHAM source](https://github.com/richgel999/lzham_codec/tree/v1_0_stable1) · [Build receipts](results/linux-streams-source-builds.json) · [Raw samples](results/linux-streams-source.csv) · [Medians](results/linux-streams-source-summary.csv) · [Round-trip checks](results/linux-streams-source-checks.json)

All 36 trials in this run restored the input exactly, with stable encoded hashes. LZHAM produced 1,716,458 bytes on Hamburg, with median encode and decode times of 7,812.6 ms and 147.2 ms. Snzip produced 4,637,878 bytes on the same input, with median times of 60.8 ms and 41.8 ms. [Source-run medians](results/linux-streams-source-summary.csv)

## Reproduce

Prepare the development and transfer fixtures using their existing builders. Download the packages listed in `linux-streams-host.json` at the recorded versions with `apt-get download`, and extract each DEB into the same disposable prefix with `dpkg-deb -x`. Python 3.12 and `python3-psutil` are needed to reuse the existing stock fixture validator. Run from this directory on Ubuntu 24.04, using actual fixture paths and a native Linux temporary directory.

```sh
PYTHONPATH="$scratch/prefix/usr/lib/python3/dist-packages" \
python3 linux_streams.py --prefix "$scratch/prefix" --packages "$scratch/packages" \
  --scratch "$scratch" --output "$scratch/linux-streams" \
  --fixtures "$development_fixtures" results/fixtures.json \
  --fixtures "$transfer_fixtures" results/transfer-fixtures.json \
  --reference results/stock-profiles-inputs.json \
  --case ripgrep --case dwd-hamburg --case silesia-dickens --core 0
```

For the source-built run, use the commands and source fingerprints in the build receipts. Put `snzip` and `lzhamtest` in the same disposable prefix and record their built binary SHA-256 values in a local copy of the receipt. Pass that copy with `--sources`, select `--profile snzip-framing --profile lzham-d23-m2-t0 --profile lz4-1 --profile zstd-6`, and give the run a different output prefix. [Source build flags and fingerprints](results/linux-streams-source-builds.json)

# Four-channel typed archive experiment

A complete single-file archive tests the byte layout that produced the smallest prior Rust probe on the Hamburg records. The same layout, block size, and fallback rules were fixed before this run. [Earlier lane probe](results/lane-probe-summary.csv) · [Typed archive implementation](typed-density/src/main.rs)

## Workloads and format

- Hamburg contains 8,414,208 bytes of real DWD observations in 525,888 records. Each record holds four little-endian 32-bit measurements. The measured file and the original filename match the pinned transfer fixture. [DWD fixture and source](validation_fixtures.md) · [Exact fixture manifest](results/transfer-fixtures.json)
- The existing generated `numeric` fixture adds a 16,777,216-byte check with four different little-endian `u32` channels. It uses the same fixed profiles, with no parameter changes or native baseline runs on this second fixture. [Generated fixture recipe](fixtures.md) · [Exact fixture manifest](results/fixtures.json)
- Typed mode operates on 256 KiB blocks. It transposes the 16 byte positions in each row into 16 planes, applies wrapping byte subtraction within each plane, and compresses the planes as separate Zstd frames. Each block resets the predictor and each stream falls back to raw bytes when useful. Plain mode keeps the same block size and uses one stream for the untransformed bytes. Both modes use Zstd 1.6.0 at levels 3, 8, and 16.
- Every byte count includes the full archive. The header stores a version, original UTF-8 basename, original byte length and transform ID. Length-tagged streams and two BLAKE3 hashes cover the restored content and the archive envelope. The prototype preserves one filename and its data bytes. Timestamps, permissions, directories and general archive metadata are outside its format.

The caller supplies the known 16-byte record layout by choosing `typed`. The executable checks complete record boundaries and accepts arbitrary bytes in `plain` mode. It has no automatic schema detector or selector.

## Timing

Windows 11, one pinned logical CPU (CPU 4), NTFS scratch on the same volume, one warmup and three measured rounds in randomized order with seed 817316. Each encode and restore measures native subprocess wall time, process startup, codec work and writing the complete output. Input preparation and SHA-256 verification happen outside timing. The OS cache remains warm, and commands do not call `fsync`. The desktop host and volume remained shared.

Native comparison commands use pinned standalone 7-Zip 26.06 x64 LZMA2 at `-mx=5` and `-mx=9`, and the vendor WinRAR 7.23 console in RAR5 mode at `-m5 -s -md32m`. Each tool uses one thread. The WinRAR installer and console executable both passed Authenticode validation. Every restore had to reproduce exactly one expected filename, its complete length and the original SHA-256. [7-Zip downloads](https://www.7-zip.org/download.html) · [WinRAR downloads](https://www.rarlab.com/download.htm) · [Commands, versions and signatures](results/typed-density-host.json)

## Hamburg results

All 60 trials across both fixtures restored the exact filename and SHA-256. Every method and fixture pair produced one stable archive hash. The Hamburg medians use the three measured rounds. [Raw samples](results/typed-density.csv) · [Medians and ranges](results/typed-density-summary.csv)

| Method | Complete bytes | Create median | Restore median |
| --- | ---: | ---: | ---: |
| Plain Zstd 3 | 3,055,466 | 90.86 ms | 50.45 ms |
| Typed Zstd 3 | 1,190,404 | 57.97 ms | 54.98 ms |
| Plain Zstd 8 | 2,639,770 | 284.45 ms | 58.26 ms |
| Typed Zstd 8 | 1,153,828 | 168.73 ms | 51.53 ms |
| Plain Zstd 16 | 1,931,415 | 1,955.96 ms | 57.02 ms |
| Typed Zstd 16 | 1,115,774 | 606.91 ms | 53.64 ms |
| 7-Zip LZMA2, `-mx=5` | 1,330,733 | 4,275.96 ms | 122.99 ms |
| 7-Zip LZMA2, `-mx=9` | 1,330,304 | 5,310.99 ms | 146.98 ms |
| WinRAR RAR5, `-m5 -s` | 1,253,585 | 1,520.46 ms | 123.54 ms |

With the Hamburg schema supplied, typed Zstd 3 was **5.04% smaller** than the smallest measured native archive, with **26.23× faster creation** and **2.25× faster restoration** at these settings. Typed Zstd 16 was **10.99% smaller**, with **2.51× faster creation** and **2.30× faster restoration**. Against plain Zstd 3 within the same format, typed Zstd 3 used 61.04% fewer bytes and reduced creation time, while restoration took 4.53 ms longer.

The previous Windows archive cohorts reached 1,253,585 bytes with WinRAR and 1,330,304 bytes with 7-Zip. The Linux native XZ stream reached 1,334,188 bytes and the Windows stock Brotli stream reached 2,464,298 bytes on the same input. A specialist Blosc2 Zstd 8 chunk reached **1,100,897 bytes**, 14,877 bytes smaller than the best complete typed archive here. That chunk reports in-memory compression and omits the original filename and archive envelope. The results apply to the measured profiles and this known layout. [Windows program finals](results/program-finals-dwd-hamburg-summary.csv) · [Earlier archive profiles](results/archive-profiles.csv) · [Linux stock streams](results/linux-streams-summary.csv) · [Windows stock streams](results/stock-profiles-summary.csv) · [Blosc2 chunk results](results/specialist-blosc2-summary.csv)

## Cross-checks

On the generated four-channel records, typed Zstd 3 produced 1,944,403 bytes versus 8,395,463 for plain Zstd 3. Creation took 95.98 ms versus 146.37 ms, and restoration took 94.10 ms versus 74.64 ms. This confirms reversibility on a second value distribution and shows that restoration cost can rise with the transform. The generated case adds no second real-dataset replication.

An untimed CLI check used the original 10,192,446-byte Dickens text. Plain mode restored it exactly from a 4,042,389-byte archive. Typed mode rejected its partial record, a flipped archive byte failed checksum validation, and both create and extract preserved outputs that already existed. [Generic-file and integrity receipt](results/typed-density-fallback.json)

## Reproduce

Build the nested Rust crate with `cargo build --manifest-path typed-density/Cargo.toml --release --locked`. Prepare the existing public and generated fixtures using their recorded builders. Run the measurement driver in PowerShell, supplying disposable scratch and results directories and the executables recorded in the host receipt.

```powershell
python .\typed_density.py `
  --input $transferFiles .\results\transfer-fixtures.json `
  --input $developmentFiles .\results\fixtures.json `
  --typed $typedExe --sevenzip $sevenZipExe --rar $rarExe --rar-package $rarInstaller `
  --scratch $scratch --results $output --core 4
```

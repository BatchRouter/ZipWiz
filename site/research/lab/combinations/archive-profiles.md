# Native archive profiles

This sweep compares named settings in the stock 7-Zip Extra 26.06 Windows x64 executable and Windows bsdtar 3.8.9 on the exact eight development and two transfer fixture trees. The archive settings also cover six representative profiles on the full 100,000,000-byte enwik8 file. Each tool creates its own archive and restores it using its native CLI. [Development fixtures](fixtures.md) · [Transfer fixtures](validation_fixtures.md) · [Pinned 7-Zip distribution](https://www.7-zip.org/download.html)

| Format | Executed settings on each development and transfer fixture |
|---|---|
| 7z LZMA2 | Levels 1, 5 and 7 crossed with solid on or off. All six request a 16 MiB dictionary and 64 fast bytes. At level 5 solid, also try a 1 MiB dictionary with 64 fast bytes and a 16 MiB dictionary with 32 fast bytes. |
| 7z PPMd | Solid, level 5, 16 MiB model memory, order 6. |
| ZIP Deflate | 7-Zip writes each level 1, 5 and 9. Individual members can be stored if this is what the native writer chooses. |
| ustar with gzip | Levels 1 and 9, with gzip timestamp disabled. |
| ustar with bzip2 | Levels 1 and 9. |
| ustar with xz | Levels 1 and 3. |
| ustar with zstd | Level 3. |

The 7-Zip switches are requested encoder settings. The stored dictionary can be smaller when the input fits in a smaller history. The `-mmt=1` flag is present for native 7-Zip pack and restore. The xz filter explicitly uses one thread, and the zstd filter defaults to zero extra workers. All processes inherit one logical CPU. [7-Zip method switches](https://7-zip.opensource.jp/chm/cmdline/switches/method.htm) · [Libarchive xz filter settings](https://raw.githubusercontent.com/libarchive/libarchive/v3.8.9/libarchive/archive_write_add_filter_xz.c) · [Libarchive zstd filter settings](https://raw.githubusercontent.com/libarchive/libarchive/v3.8.9/libarchive/archive_write_add_filter_zstd.c)

The enwik8 subset uses 7z LZMA2 levels 1 and 7 solid, ZIP Deflate 5, tar.gzip 9, tar.xz 3 and tar.zstd 3. It includes a fast stream, established interchange formats and higher-effort settings. Its single input means the solid versus non-solid distinction has no cross-file effect. [Pinned enwik8 fixture](results/scale-fixtures.json)

## Measurement

There is one unscored warm round and two measured rounds with seed 606812. Each round visits all 196 fixture/profile pairs in a new deterministic shuffled order. The outer wall timer includes process startup, input reads, compression or decompression, output writes and close. Create and restore use a fresh archive and restore directory for every run. Source inventories are checked against the original fixture manifests before the run. Every restore must match the regular-file names, byte counts and SHA-256 digests, including the warm round. Independent verification and scratch cleanup take place outside the two timers. CPU affinity is set to logical CPU 8. The contemporaneous stream lane can share storage I/O and memory bandwidth even with a separate affinity. The OS cache was not cleared. Full native CLI measurements should be compared with other full native CLI measurements. File data can be served by the Windows page cache, and elapsed time does not include flushing every file to durable storage.

Each profile uses one native command for creation and one for restoration. The runner stops at the first timed subprocess failure or verification failure and leaves only fully verified rows in a recoverable prefix. Use the run manifest to determine expected case/profile pairs and sample counts before ranking partial results. The native process timeout is 180 seconds per create or restore. Archive payloads and restored files live in disposable OS temporary directories.

The run completed 588 verified restores across 196 cells, including 392 scored rows. Every cell produced the same archive size and SHA-256 digest in all three repetitions. The measured timings reflect this shared Windows host. CPU 8 and the stream lane's CPU 2 map to different physical cores of the Ryzen 5 3600. A separate 7za process with full affinity was observed during part of scored round 1. The raw rows and the summary's minimum and maximum show the timing spreads.

## 100 MB Wikipedia extract

These are complete native archive sizes and medians of the two scored runs per cell. Every restore matched the pinned enwik8 bytes.

| Profile | Archive bytes | Create s | Restore s |
|---|---:|---:|---:|
| 7z LZMA2-7 solid | 25,733,158 | 70.846 | 0.846 |
| 7z LZMA2-1 solid | 30,377,324 | 37.257 | 1.092 |
| tar.xz-3 | 31,233,216 | 52.767 | 1.806 |
| ZIP Deflate-5 | 35,194,836 | 13.207 | 0.624 |
| tar.zstd-3 | 35,577,136 | 1.045 | 0.313 |
| tar.gzip-9 | 36,475,813 | 7.417 | 0.287 |

7z LZMA2-7 solid was 27.67% smaller and took 67.8 times as long to create as tar.zstd-3. It was also 18.53% smaller than the best archive from the separate 80-recipe Rust size sweep on this fixture. Compare restore and create latencies within the native CLI lane. Individual timings varied on the shared Windows host. For example, the scored 7z LZMA2-1 creates took 21.606 and 52.907 seconds and produced identical bytes. [Native raw samples](results/archive-profiles.csv) · [Rust scale results](results/scale-summary.csv)

## Which settings changed the outcome

| Fixture | LZMA2-5, 16 MiB solid | LZMA2-5, 16 MiB non-solid | LZMA2-5, 1 MiB solid |
|---|---:|---:|---:|
| Generated version tree | 2,559,425 B | 12,480,122 B | 11,236,949 B |
| Three Zstandard releases | 1,891,348 B | 7,173,966 B | 5,615,055 B |

Solid coding reduced size by 79.49% and 73.64% at the same requested dictionary size. Much of the gain went away with the 1 MiB dictionary. For the releases, solid 16 MiB wrote in 6.138 s and restored in 1.578 s, while tar.zstd-3 wrote 6,732,071 bytes in 0.675 s and restored in 1.405 s. The two stock configurations make distinct size and creation-time trade-offs on this fixture.

On Dickens, ZIP Deflate-9 saved only 3,134 bytes over Deflate-5 while median creation increased from 1.404 to 8.179 s. PPMd wrote 2,341,442 bytes in 1.073 s and restored in 1.058 s. On the tiny-file tree, tar.bzip2-9 gave the smallest archive at 18,647 bytes. Three solid LZMA2 settings tied for second at 19,764 bytes, including level 7 with its median create time of 0.154 s. The 1.885 s median for tar.bzip2-9 includes opening and reading all 864 files on the shared host. [All 196 summary rows](results/archive-profiles-summary.csv)

## Reproduction

Run in PowerShell from `research/zipwiz`. Set the three fixture-root variables to the parent directories containing the normalized fixture case directories. `$sevenZip` and `$bsdTar` point to the exact pinned executables. Use a new result directory for each run.

```powershell
python -B combinations/archive_profiles.py `
  --dev $devRoot --dev-manifest combinations/results/fixtures.json `
  --transfer $transferRoot --transfer-manifest combinations/results/transfer-fixtures.json `
  --scale $scaleRoot --scale-manifest combinations/results/scale-fixtures.json `
  --sevenzip $sevenZip --tar $bsdTar --results $resultDirectory --core 8
```

[Raw verified samples](results/archive-profiles.csv) · [Medians by fixture and profile](results/archive-profiles-summary.csv) · [Run manifest and exact arguments](results/archive-profiles-host.json)

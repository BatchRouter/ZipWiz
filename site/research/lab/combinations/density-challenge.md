# Can ZipWiz produce the smallest archive?

This density challenge compares complete, restorable archives on two pinned public source trees. It tests a separate Rust prototype and keeps the existing ZipWiz Lab formats available as controls. The goal is to find a viable size-first mode and measure its cost.

## Approach

The prototype writes one ZWD file. It encodes the file count, shared path prefixes, path suffixes, byte lengths and optional backward file references as compact integers. It places the file table ahead of solid file data and compresses both together. The archive header stores the codec, exact decoded length and BLAKE3 of the entire decoded table and payload. The decoder reconstructs names and data from this one file. It verifies integrity and validates all names, sizes and references before creating the destination.

The three orderings are full relative path, lowercase filename extension followed by full path, and path after the first directory followed by full path. The last ordering places corresponding files from successive releases next to each other on a versioned tree. Optional whole-file deduplication uses BLAKE3 to locate a candidate, then compares the bytes before emitting a backward reference. Prefix encoding and references are carried inside the archive.

With path order, prefix encoding reduced the uncompressed ripgrep table from 7,083 to 3,304 bytes and the Zstandard releases table from 80,208 to 30,296 bytes. These counts hold the table schema constant and compare shared prefixes with full paths. In the type-ordered deduplication pass, 21,006 and 6,546,102 bytes of exactly repeated file data, respectively, were replaced by references before compression. The final archive figures include those references and all framing. A solid compressor can already represent repeated bytes through match references, so the final savings can be much smaller.

The LZMA2 profiles use the Rust container with external XZ Utils 5.4.5 running a single thread and a 32 MiB dictionary. Standard level 9, extreme level 9, and extreme level 9 with the positional context parameter set to zero were tested. These are hybrid Rust and XZ workflows. The Zstandard profiles use the Rust crate with bundled Zstandard 1.6.0 at levels 16 and 22. ZWD is an experimental format. Extracting a single file would require decoding the solid stream.

## Matched inputs and controls

| Fixture | Regular files | Bytes | Source receipt |
| --- | ---: | ---: | --- |
| ripgrep upstream source | 212 | 3,025,946 | [Screen fixtures](results/fixtures.json) |
| Three successive Zstandard releases | 1,885 | 24,557,218 | [Transfer fixtures](results/transfer-fixtures.json) |

The driver checked the exact relative path, size and SHA-256 of every file against the original receipts and checked the same fields after each restore. The archive contract covers UTF-8 regular-file paths, lengths and contents, including empty files. Empty directories, symbolic links, hard-link identity, ownership, permissions and timestamps are outside this comparison. The prototype bounds decoded data and its file table at 256 MiB.

The stock controls use native 7-Zip 25.01 with solid LZMA2 at levels 5 and 9, type sorting at level 9, a tuned level 9 type-sort profile with the 32 MiB dictionary and positional contexts set to zero, and PPMd order 6 with 16 MiB and 64 MiB. The same file list is supplied to 7-Zip as fixture setup and its time metadata options are off. GNU tar plus XZ level 6 adds context and carries native tar headers. The frozen native ZipWiz Lab at `0c55cec977cf1b00195dbff352820a07352926f3` covers solid zstd8, automatic sampling and content-defined deduplication. The host receipt gives the exact stock flags and binary hashes.

Every result includes the complete archive and its metadata. Each cell has one warmup followed by two measured repetitions with the recipe order shuffled. Pack and restore are end-to-end wall-clock durations through native process completion, with fresh output directories. Pack includes the external XZ process for hybrid recipes. Size and content verification run outside the timers. The benchmark hashes archives before extraction, so restore uses a warm file cache. Each subprocess had a 240-second limit. The benchmark used Ubuntu 24.04 under WSL2 on logical CPU 8 and native Linux scratch. Other benchmark activity could share host resources.

[Raw samples](results/density-challenge.csv) · [Medians](results/density-challenge-summary.csv) · [Host and executable provenance](results/density-challenge-host.json)

## Results

The same size-first recipe led both trees. It sorts by file type, uses exact whole-file references and applies XZ LZMA2 extreme level 9 with positional context set to zero.

On `ripgrep`, the prototype saved 3,426 bytes (0.83%) compared with the smallest matched stock control and took 0.23 seconds more to pack. On `zstd-releases`, the prototype saved 19,777 bytes (1.05%) compared with the smallest matched stock control and took 2.95 seconds less to pack.

| Fixture | Verified workflow | Bytes | Pack ms | Restore ms |
| --- | --- | ---: | ---: | ---: |
| `ripgrep` | `density-type-xz9e-pb0-dedup` | 410,465 | 1,270.6 | 115.9 |
| `ripgrep` | `7zz-lzma2-9-text-type` | 413,891 | 1,045.3 | 65.0 |
| `ripgrep` | `7zz-lzma2-5` | 429,001 | 693.7 | 66.1 |
| `ripgrep` | `7zz-lzma2-9` | 418,318 | 718.4 | 66.0 |
| `ripgrep` | `7zz-ppmd-6-16m` | 416,809 | 165.5 | 268.0 |
| `ripgrep` | `density-history-zstd22-dedup` | 423,320 | 1,346.2 | 67.3 |
| `ripgrep` | `lab-solid-zstd8` | 482,228 | 115.5 | 68.3 |
| `zstd-releases` | `density-type-xz9e-pb0-dedup` | 1,869,325 | 5,857.4 | 444.8 |
| `zstd-releases` | `7zz-lzma2-9` | 1,889,102 | 8,804.3 | 393.0 |
| `zstd-releases` | `7zz-lzma2-5` | 1,915,088 | 7,275.1 | 443.7 |
| `zstd-releases` | `7zz-ppmd-6-16m` | 5,943,300 | 2,094.4 | 2,430.7 |
| `zstd-releases` | `density-path-zstd22-dedup` | 1,906,050 | 6,189.3 | 291.9 |
| `zstd-releases` | `lab-cdc-dedup` | 5,921,492 | 219.8 | 369.2 |

Every one of the 40 fixture and recipe cells completed its warmup and two measured round trips. Archive bytes and SHA-256 were stable across the three trials of each cell. An independent check moved the source tree, restored both prototype codecs, and confirmed that damaged integrity digests were rejected before the destination was created.

The earlier Windows archive sweep recorded 416,171 bytes for ripgrep with PPMd order 6 and 16 MiB, and 1,891,348 bytes for the Zstandard releases with solid LZMA2. The new smallest archives also beat those prior sizes. Timing comparisons use the new Linux runs. [Prior archive profiles](results/archive-profiles.csv)

Type grouping, exact references and the denser codec are a viable experimental size-first preset for these source trees. The two trees were available during development, so this is fixture-specific evidence. Heavy compression trades CPU time and random access for size.

## Reproduce

Build the prototype and the frozen Lab natively on Linux. Use the original fixture generators and a Linux scratch directory.

```sh
cargo build --locked --release --manifest-path research/zipwiz/combinations/density-lab/Cargo.toml
python3 research/zipwiz/combinations/density_challenge.py \
  --fixture-root "$fixture_root" --validation-root "$validation_root" \
  --source research/zipwiz/combinations/density-lab --density "$density_elf" \
  --lab "$frozen_lab_elf" --7zz "$seven_zip_elf" --rustc-receipt "$rustc_receipt" \
  --scratch "$linux_scratch" --output-dir "$result_dir" --cpu 8
```

Use the release asset and binary hashes in the [Linux archive lane](results/linux-archivers-host.json) to verify 7-Zip 25.01 and the frozen Lab. Capture the compiler receipt with `rustc -vV`.

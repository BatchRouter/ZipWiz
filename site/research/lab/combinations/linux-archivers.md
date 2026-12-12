# Linux archive program benchmarks

The Linux lane starts with regular files and ends with a complete restoration of their directory tree. Each program ran as a native Linux executable in Ubuntu 24.04 under WSL2. The benchmark pinned all subprocesses to logical CPU 6 and kept inputs, intermediates, outputs and restorations on the Linux filesystem. Compare timings within this lane. Other benchmark lanes could share host memory and storage.

## Public fixtures

| Case | Contents | Files | Input bytes |
| --- | --- | ---: | ---: |
| ripgrep | Pinned upstream source tree | 212 | 3,025,946 |
| dwd-hamburg | Ten years of Hamburg weather observations projected into four signed 32-bit lanes | 1 | 8,414,208 |
| silesia-dickens | Dickens English text from the Silesia corpus | 1 | 10,192,446 |

Every source file and its Linux copy matched the relative path, byte count and SHA-256 from the [screen fixture receipt](results/fixtures.json) or [validation fixture receipt](results/transfer-fixtures.json). Those receipts identify the original public downloads. The weather projection preserves the values of the four selected columns in source order. [Fixture preparation](fixtures.md) · [DWD projection and attribution](validation_fixtures.md#deutscher-wetterdienst-observations)

## Measurement

- The runner shuffled fixture and method order with a fixed seed. Each completed cell has one warmup and two measured samples. Tables use the median of the two measured samples.
- Pack and restore are wall-clock durations through native process completion. They include process startup, final output writes, extra archive conversion steps such as tar with Lrzip, and repository initialization where applicable. Hashing and comparison run outside those timers. Hashing the packed artifacts before restoration makes these warm-cache restore measurements. The benchmark does not flush the page cache or measure durability after fsync.
- Restore writes into a fresh path. Verification checks the exact set of regular-file relative names, sizes and SHA-256 hashes. The fixture scope excludes symbolic links, ownership, permissions and empty directories. Each tool had a 45-second per-command limit and a 512 MiB limit for any single output file.
- Archive size counts all files required for restoration. For DAR this includes every slice. Repository bytes include all Borg or restic storage files and the restic restore-password file. Borg used an unencrypted repository and restic used its default encryption. Those rows model a new local repository and a first backup, with independent restore cache configuration. Image and repository results have their own categories. Temporary tar intermediates are timed and discarded.
- GNU sharutils restored only its own uuencoded script for each pinned fixture. Bubblewrap isolated the restoration with a read-only tool view, a writable scratch directory, an empty process environment with explicit tool paths, and no network namespace shared with the host.
- The lab used the same file-tree create and extract entry points as the previous experiments. It ran as a native release ELF built with locked Cargo dependencies from commit `0c55cec977cf1b00195dbff352820a07352926f3`. The binary SHA-256 is `94ae12b2ce134b2fe71532799f872b19d975c8846a381f754ffb9ce5c6820da9`. The two configurations are `path-solid-zstd8` and `auto-sampled-v1`.

[All samples](results/linux-archivers.csv) · [Host, input identity, tool versions and binary hashes](results/linux-archivers-host.json)

## Results

61 of 63 fixture and workflow combinations completed the warmup and both measured restores. 17 distinct stock programs or suites completed at least one full fixture, along with two ZipWiz Lab configurations.

| Fixture | Workflow | Archive bytes | Pack ms | Restore ms |
| --- | --- | ---: | ---: | ---: |
| `ripgrep` | `gnu-tar-xz6` | 422,448 | 1,687.4 | 144.5 |
| `ripgrep` | `gnu-tar-zstd3` | 556,993 | 49.9 | 144.2 |
| `ripgrep` | `lab-solid-zstd8` | 482,228 | 170.9 | 92.6 |
| `ripgrep` | `lab-auto-sampled` | 607,108 | 69.1 | 90.3 |
| `dwd-hamburg` | `7zz-lzma2-5` | 1,330,733 | 7,085.1 | 175.5 |
| `dwd-hamburg` | `gnu-tar-zstd3` | 2,978,849 | 143.1 | 67.0 |
| `dwd-hamburg` | `lab-solid-zstd8` | 2,654,447 | 395.8 | 68.1 |
| `dwd-hamburg` | `lab-auto-sampled` | 2,457,085 | 116.2 | 66.6 |
| `silesia-dickens` | `7zz-lzma2-5` | 2,831,369 | 23,137.4 | 268.5 |
| `silesia-dickens` | `gnu-tar-zstd3` | 3,668,402 | 565.1 | 191.2 |
| `silesia-dickens` | `lab-solid-zstd8` | 3,308,790 | 790.9 | 208.3 |
| `silesia-dickens` | `lab-auto-sampled` | 4,042,945 | 262.4 | 137.8 |

The table shows the smallest verified stock archive on each fixture, GNU tar with zstd level 3, and both Lab profiles. The raw receipt contains the other archive, image and repository profiles.

GNU ar restored the two single-file fixtures. Its path-preserving extraction failed on the nested ripgrep tree. ARJ restored both single-file fixtures and exceeded the 45-second bound on ripgrep. These two ripgrep cells retain the failure reason and have blank timing and size fields.

## Reproduce

Build the frozen lab with `git archive 0c55cec:research/zipwiz/combinations` and run `cargo build --locked --release --bin zipwiz-lab` from the unpacked source. Prepare the public fixtures with the linked generators. Download the Ubuntu packages listed in the host receipt with `apt-get download name=version` and unpack each needed package into an isolated prefix with `dpkg-deb -x`. The host receipt records hashes for the downloaded packages and the binaries used.

The run used the upstream Linux x86-64 7-Zip and DwarFS assets from their pinned releases. Check their digests from the host receipt before extracting. [7-Zip 25.01](https://github.com/ip7z/7zip/releases/tag/25.01) · [DwarFS 0.15.10](https://github.com/mhx/dwarfs/releases/tag/v0.15.10)

```sh
python3 research/zipwiz/combinations/linux_archivers.py \
  --fixture-root "$fixture_root" --validation-root "$validation_root" \
  --prefix "$isolated_package_prefix" --7zz "$seven_zip_elf" --dwarfs-bin "$dwarfs_bin" \
  --lab "$frozen_lab" --package-receipt "$package_receipt" --rustc-receipt "$rustc_receipt" \
  --scratch "$linux_scratch" --output-dir "$result_dir" --cpu 6
```

The package receipt is tab-delimited, with package name, version and package SHA-256. Generate the compiler receipt with `rustc -vV`. Paths supplied to the command must already identify the fixture roots and binaries. The isolated package prefix provides userspace tools without installing them into the host operating system.

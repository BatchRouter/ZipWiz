# ZipWiz

ZipWiz is a Rust archive manager from [BatchRouter](https://batchrouter.com). Browse archives on the desktop or use `zwz` to create, inspect and extract them from a terminal. Both use the same engine on Windows, macOS and Linux.

[Website](https://batchrouter.github.io/ZipWiz/) · [Downloads](https://github.com/BatchRouter/ZipWiz/releases) · [Benchmark results](https://batchrouter.github.io/ZipWiz/research/release/)

## Install

Choose the full desktop package for file-manager actions and the bundled 7-Zip reader, or the smaller standalone `zwz` package for scripts. The installation guide covers Windows x64 and ARM64, Intel and Apple Silicon Macs, and x64 and ARM64 Linux. [Installation, checksums and removal](docs/install.md)

With stable Rust and a native C/C++ toolchain installed, this command builds and installs the standalone CLI on all three systems. Cargo reads the exact dependency versions in the lockfile.

```sh
cargo install --locked --git https://github.com/BatchRouter/ZipWiz.git --rev 1e02b0714e8d450ca97a6040712682d359471355 zipwiz-cli
```

## Quick start

```sh
zwz create photos.zwz Photos
zwz list photos.zwz
zwz test photos.zwz
zwz extract photos.zwz Restored
```

For a conventional ZIP, run `zwz create photos.zip Photos`. For a password-protected native archive, run `zwz create private.zwz Documents --password` and enter the passphrase at the prompt. [CLI reference](docs/cli.md)

<a id="create-your-first-archive"></a>

## Features

- Select files or folders in the desktop app and choose **Create**. The compression slider offers **Quick**, **Standard** (default), and **Maximum**. The estimate samples the selected input. In the terminal, try `zwz estimate Photos --preset maximum`. [Desktop guide](docs/desktop.md)
- Open an archive, sort the file list and extract individual entries. Choose small, medium or large toolbar icons under **View**. Use Explorer, Finder, Nautilus or Dolphin to start an operation from a selection. [File-manager setup](docs/install.md)
- Create and read native ZWZ, ZIP, 7z, TAR and supported compressed streams. Full packages include a backend for more formats, including ordinary RAR archives. Writing RAR requires a separate RAR CLI. Run `zwz formats --json` for the installed reader and writer capabilities. [Format support](docs/formats.md)
- Add, replace, rename or remove members in supported writable archives. Split an archive into volumes or prepare recovery data in advance. Recovery reconstructs one damaged unit per group of eight and verifies the recovered output. [Editing](docs/operations.md) · [Volumes and recovery](docs/recovery.md)

<a id="installation"></a>
<a id="updating-and-recovering-archives"></a>
<a id="evidence-and-compatibility"></a>

## Research and benchmarks

The first study tested **80 Rust configurations** and compared **53 external executable identities**. Its results informed the native format's codec choices. The subsequent product benchmark timed complete archive creation and restoration on three pinned source trees and a numeric weather fixture. The public results show the five best profiles first, the 0–100 scoring formula, and the underlying sizes and times. [Study and design decisions](docs/research.md) · [Interactive results](https://batchrouter.github.io/ZipWiz/research/) · [Format specification](docs/zwz-format.md)

On the weather fixture, Maximum produced 1,063,501 bytes versus 1,330,304 bytes with 7-Zip LZMA2-9. On all three source trees, 7-Zip PPMd-7 produced the smallest archive. Of 192 attempts, 191 restored every checked path, byte and timestamp. One timed Maximum restore exceeded the cutoff. The report identifies the measured Windows binary and separately records archive identity across builds. [Method and results](docs/performance.md) · [Individual trials](evidence/performance.csv) · [Reader fixtures](fixtures/)

## Build from source

Use stable Rust and the native dependencies for your platform. From this checkout run:

```sh
cargo build --locked --release -p zipwiz-cli -p zipwiz-desktop
cargo test --locked --workspace --all-targets
```

The build produces `zwz` and `zipwiz-desktop` under `target/release`, with the `.exe` extension on Windows. [Contributing](CONTRIBUTING.md)

## The Wiz family

Find the file you need with SearchWiz, review disk usage with SpaceWiz, copy files with CopyWiz and archive them with ZipWiz. StartWiz is the suite's installer portal. CoreWiz provides its shared Rust components and design guidance. [StartWiz](https://batchrouter.github.io/StartWiz/) · [CoreWiz](https://github.com/BatchRouter/CoreWiz) · [BatchRouter](https://batchrouter.com)

## License

Original ZipWiz code is licensed under Apache-2.0. Full packages include the independent 7-Zip backend with its own license and corresponding source. [License](LICENSE) · [Third-party notices](NOTICE)

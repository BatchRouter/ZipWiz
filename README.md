# ZipWiz

ZipWiz is a Rust archive manager from [BatchRouter](https://batchrouter.com). Browse archives on the desktop or use `zwz` to create, inspect and extract them from a terminal. Both use the same engine on Windows, macOS and Linux.

[Website](https://batchrouter.github.io/ZipWiz/) · [Downloads](https://github.com/BatchRouter/ZipWiz/releases) · [Benchmark results](https://batchrouter.github.io/ZipWiz/research/release/)

<a id="installation"></a>

## Install

The desktop packages include the app, the `zwz` command and a bundled 7-Zip reader. Choose your platform for a one-command install. The download page also has standalone CLI archives and native installers. [Downloads](https://batchrouter.github.io/ZipWiz/#download) · [Installation, checksums and removal](docs/install.md)

**Windows with Scoop** installs the portable app and CLI. For Explorer context-menu integration, use the native setup wizard from Downloads.

```powershell
scoop install https://raw.githubusercontent.com/BatchRouter/StartWiz/main/bucket/zipwiz.json
```

**Linux and macOS** can use the same command in a POSIX-compatible shell with curl. It downloads the official installer, then runs it for your account. The installer checks the package checksum before installation. The download page also provides commands that verify the installer's own SHA-256 digest first. [Verify the installer](https://batchrouter.github.io/ZipWiz/#install-commands)

```sh
installer=$(curl -q -fsSL --proto '=https' --proto-redir '=https' https://batchrouter.github.io/ZipWiz/install.sh) && [ -n "$installer" ] && sh -c "$installer" sh --version v0.1.0
```

Run `zwz --version` to check the installation. The Linux and macOS installer links the CLI under `~/.local/bin`. If that directory is outside your shell's PATH, use `~/.local/bin/zwz --version`.

With stable Rust and the native build tools installed, you can build the standalone CLI on all three systems in one command.

```sh
cargo install --locked --git https://github.com/BatchRouter/ZipWiz.git --tag v0.1.0 zipwiz-cli
```

<a id="create-your-first-archive"></a>

## Quick start

```sh
zwz create photos.zwz Photos
zwz list photos.zwz
zwz test photos.zwz
zwz extract photos.zwz Restored
```

For a conventional ZIP, run `zwz create photos.zip Photos`. For a password-protected native archive, run `zwz create private.zwz Documents --password` and enter the passphrase at the prompt. [CLI reference](docs/cli.md)

<a id="updating-and-recovering-archives"></a>

## Features

- Select files or folders in the desktop app and choose **Create**. The compression slider offers **Quick**, **Standard** (default), and **Maximum**. The estimate samples the selected input. In the terminal, try `zwz estimate Photos --preset maximum`. [Desktop guide](docs/desktop.md)
- Open an archive, sort the file list and extract individual entries. Choose small, medium or large toolbar icons under **View**. Use Explorer, Finder, Nautilus or Dolphin to start an operation from a selection. [File-manager setup](docs/install.md)
- Create and read native ZWZ, ZIP, 7z, TAR and supported compressed streams. Full packages include a backend for more formats, including ordinary RAR archives. Writing RAR requires a separate RAR CLI. Run `zwz formats --json` for the installed reader and writer capabilities. [Format support](docs/formats.md)
- Add, replace, rename or remove members in supported writable archives. Split an archive into volumes or prepare recovery data in advance. Recovery reconstructs one damaged unit per group of eight and verifies the recovered output. [Editing](docs/operations.md) · [Volumes and recovery](docs/recovery.md)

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

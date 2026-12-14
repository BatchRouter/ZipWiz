# ZipWiz

ZipWiz is a free archive manager from [BatchRouter](https://batchrouter.com). Browse and extract selected files, or pack, test and restore archives with the desktop app and `zwz` command on Windows, macOS and Linux.

[Install](#installation) · [Desktop guide](docs/desktop.md) · [Website](https://batchrouter.github.io/ZipWiz/) · [Wiz suite](https://batchrouter.github.io/StartWiz/)

![ZipWiz Create archive dialog on Windows. The selected files use Standard compression, with an estimated 302.8 KiB payload and 44 ms codec time. The Quick and Maximum presets are also visible.](docs/media/readme.png)

ZipWiz samples the selected files before packing them. The example predicts a 302.8 KiB payload at Standard. Choose **Quick** for less compression effort, **Standard** for a balance, or **Maximum** to spend more time on a potentially smaller archive.

<a id="installation"></a>

## Install

The desktop packages include the app, the `zwz` command and the bundled 7-Zip helper. Choose your platform below or get a native installer or standalone CLI archive from [Downloads](https://batchrouter.github.io/ZipWiz/#download). [Installation, checksums and removal](docs/install.md)

**Windows with Scoop** installs the portable app and CLI. Use the native setup wizard for Explorer context-menu integration. The Windows executables and setup wizard are unsigned, so SmartScreen may show a prompt when you run a downloaded file. Each release lists SHA-256 checksums so you can verify it first.

```powershell
scoop install https://raw.githubusercontent.com/BatchRouter/StartWiz/main/bucket/zipwiz.json
```

**Linux and macOS with a POSIX-compatible shell and curl** install the desktop app and CLI for your account. The installer checks the package checksum. [Checksum-first installer commands](https://batchrouter.github.io/ZipWiz/#install-commands)

```sh
installer=$(curl -q -fsSL --proto '=https' --proto-redir '=https' https://batchrouter.github.io/ZipWiz/install.sh) && [ -n "$installer" ] && sh -c "$installer" sh --version v0.1.0
```

Run `zwz --version` after installation. You can run `~/.local/bin/zwz --version` on Linux or macOS if `~/.local/bin` is outside your PATH. Stable Rust and native build tools can also install the CLI with `cargo install --locked --git https://github.com/BatchRouter/ZipWiz.git --tag v0.1.0 zipwiz-cli`.

<a id="create-your-first-archive"></a>

## Quick start

From a ZipWiz checkout, pack the included [sample folder](fixtures/sample/). List its entries, test the archive and extract it to a new folder. Use any folder in place of `fixtures/sample`.

```sh
zwz create sample.zwz fixtures/sample --preset standard
zwz list sample.zwz
zwz test sample.zwz
zwz extract sample.zwz restored
```

You should see `verified sample.zwz` and get `restored/sample/hello.txt` and `restored/sample/nested/café.txt`. To produce a ZIP for sharing, use `zwz create sample.zip fixtures/sample`. Add `--password` to a native archive creation command to enter a passphrase at the prompt. [CLI reference](docs/cli.md)

<a id="updating-and-recovering-archives"></a>

## Features

**Desktop preferences in development.** Open Settings from the toolbar or the More menu, or press Ctrl+, (Command+, on Mac). Search for `preset` to choose Quick, Standard or Maximum for new archives. Archive creation also remembers your preferred format. Search for `extensions` to find the file association controls.

| Job | What you can do |
| --- | --- |
| Browse and extract | Sort or filter the file list and restore individual members. Start operations in Explorer, Finder, Nautilus or Dolphin where supported. [Desktop guide](docs/desktop.md) · [File-manager setup](docs/install.md) |
| Create archives | Choose Quick, Standard or Maximum on the desktop or with `zwz create --preset`. Try `zwz estimate fixtures/sample --preset maximum` to sample payload size and codec time. |
| Exchange files | Create and read native ZWZ, ZIP, 7z, TAR and supported compressed streams. Full packages include a backend for more formats, including ordinary RAR archives. Writing RAR requires a separate RAR CLI. Run `zwz formats --json` for installed capabilities. [Format support](docs/formats.md) |
| Edit, split or recover | Add, replace, rename or remove members in supported writable archives. Keep split parts together or prepare parity to reconstruct one missing or damaged unit per group of eight. [Editing](docs/operations.md) · [Volumes and recovery](docs/recovery.md) |

<a id="evidence-and-compatibility"></a>

## Research and benchmarks

**ZipWiz 0.2.0 makes the smallest archives we tested.** Maximum beats the best 7-Zip and WinRAR settings on every fixture: curl by 1.7–4.3%, Nushell by 1.7% and ripgrep by 3.4–3.8%, and WinRAR by 15% on the weather data. This held on Windows, macOS and Linux, x64 and ARM64. Standard restores fastest of all the tools on the macOS and Windows runners, and native restores are 2–3× faster than in 0.1.0. [0.2.0 results and method](docs/performance.md#zipwiz-020) · [Cross-OS race workflow](.github/workflows/race.yml)

The 0.1.0 study below is kept for reference. A Windows 11 Ryzen 5 3600 benchmark compared the ZipWiz 0.1.0 release candidate with 7-Zip and Windows bsdtar on three source trees and a numeric weather fixture. The timings cover complete archive creation and restore, including process startup. On the weather fixture, Maximum wrote **1,063,501 bytes** versus **1,330,304 bytes** with 7-Zip LZMA2-9. 7-Zip PPMd-7 produced the smallest archive on all three source trees. One Maximum restore exceeded the cutoff. The other 191 attempts restored every checked path, byte and timestamp. [Rankings and measurements](https://batchrouter.github.io/ZipWiz/research/release/) · [Method](docs/performance.md) · [Raw trials](evidence/performance.csv)

The published Windows x64 `zwz.exe` later reproduced all 12 native archive outputs byte for byte and verified their restores. Timings are from the earlier measured build. The separate CoreWiz lab explored 80 experimental Rust configurations and compared 53 external executable identities to inform choices such as metadata and numeric layout. [Published CLI receipt](evidence/performance-final-identity.json) · [CoreWiz lab](https://batchrouter.github.io/ZipWiz/research/) · [Format specification](docs/zwz-format.md) · [Reader fixtures](fixtures/)

## Build from source

Use stable Rust and the native build tools for your platform. Run the following in a ZipWiz checkout.

```sh
cargo build --locked --release -p zipwiz-cli -p zipwiz-desktop
cargo test --locked --workspace --all-targets
```

The build produces `zwz` and `zipwiz-desktop` under `target/release`, with the `.exe` extension on Windows. [Contributing](CONTRIBUTING.md)

## The Wiz family

Find files by name with [SearchWiz](https://batchrouter.github.io/SearchWiz/), review disk usage with [SpaceWiz](https://batchrouter.github.io/SpaceWiz/) and copy files with [CopyWiz](https://batchrouter.github.io/CopyWiz/). [McpWiz](https://batchrouter.github.io/McpWiz/) connects MCP clients to the Wiz command-line tools. [StartWiz](https://batchrouter.github.io/StartWiz/) provides the suite’s downloads and [CoreWiz](https://batchrouter.github.io/CoreWiz/) maintains shared Rust components and design guidance. [BatchRouter](https://batchrouter.com)

## License

Original ZipWiz code is licensed under Apache-2.0. Full packages include the independent 7-Zip backend with its own license and corresponding source. [License](LICENSE) · [Third-party notices](NOTICE)

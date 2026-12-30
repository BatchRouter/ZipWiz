<p align="center"><img src=".github/wiz-mark.svg" width="96" height="96" alt=""></p>
<h1 align="center">ZipWiz</h1>
<p align="center">Pack, browse, test, or restore an archive from the desktop or with the <code>zwz</code> command.</p>

<a id="installation"></a>

## Install

**[Download the universal installer for ZipWiz (.ewz)](https://github.com/BatchRouter/ZipWiz/releases/latest/download/ZipWiz-Setup.ewz)**

Windows x64 and ARM64 · macOS Intel and Apple Silicon · Linux x64 and ARM64.

Open the file with [ExeWiz](https://batchrouter.github.io/ExeWiz/). For several apps at once, use [StoreWiz](https://batchrouter.github.io/StoreWiz/). [Installer SHA-256 checksums](https://github.com/BatchRouter/ZipWiz/releases/latest/download/SHA256SUMS)


---

**Windows x64 or ARM64 · PowerShell with [Scoop](https://scoop.sh/)**

```powershell
scoop install https://raw.githubusercontent.com/BatchRouter/StartWiz/main/bucket/zipwiz.json
```

**Linux and macOS · Terminal with curl**

```sh
installer=$(curl -q -fsSL --proto '=https' --proto-redir '=https' https://batchrouter.github.io/ZipWiz/install.sh) && [ -n "$installer" ] && sh -c "$installer" sh --version v0.3.15
```

The desktop packages include the app, the `zwz` command and the bundled 7-Zip helper. Get a native installer or standalone CLI archive from [Downloads](https://batchrouter.github.io/ZipWiz/#download). [Installation, checksums and removal](docs/install.md)

**Scoop** installs the portable app and CLI. Use the native setup wizard for Explorer context-menu integration. The Windows executables and setup wizard are unsigned, so SmartScreen may show a prompt when you run a downloaded file. Each release lists SHA-256 checksums so you can verify it first.

**Shell installer** install the desktop app and CLI for your account. The installer checks the package checksum. [Checksum-first installer commands](https://batchrouter.github.io/ZipWiz/#installer-verification)

Run `zwz --version` after installation. You can run `~/.local/bin/zwz --version` on Linux or macOS if `~/.local/bin` is outside your PATH. Stable Rust and native build tools can also install the CLI with `cargo install --locked --git https://github.com/BatchRouter/ZipWiz.git --tag v0.3.15 zipwiz-cli`.

<details>
<summary>All downloads</summary>

| System | Installer | Without installing |
| --- | --- | --- |
| Every system, with [ExeWiz](https://batchrouter.github.io/ExeWiz/) | [ZipWiz-Setup.ewz](https://github.com/BatchRouter/ZipWiz/releases/latest/download/ZipWiz-Setup.ewz) |  |
| Windows x64 | [Setup](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-windows-x64-setup.exe) | [ZIP](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-windows-x64-portable.zip), [cli.zip](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-windows-x64-cli.zip) |
| Windows ARM64 | [Setup](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-windows-arm64-setup.exe) | [ZIP](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-windows-arm64-portable.zip), [cli.zip](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-windows-arm64-cli.zip) |
| macOS 12 or later | [Disk image](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-macos-universal.dmg), [Package](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-macos-universal.pkg), [Disk image for Apple silicon](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-macos-apple-silicon.dmg), [Disk image for Intel](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-macos-intel.dmg) | [Apple silicon](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-macos-apple-silicon.tar.gz), [Intel](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-macos-intel.tar.gz), [apple-silicon-cli.tar.gz](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-macos-apple-silicon-cli.tar.gz), [intel-cli.tar.gz](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-macos-intel-cli.tar.gz) |
| Linux x64 | [DEB](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-linux-x64.deb), [RPM](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-linux-x64.rpm) | [AppImage](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-linux-x64.AppImage), [tar.gz](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-linux-x64.tar.gz), [cli.tar.gz](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-linux-x64-cli.tar.gz) |
| Linux ARM64 | [DEB](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-linux-arm64.deb), [RPM](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-linux-arm64.rpm) | [AppImage](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-linux-arm64.AppImage), [tar.gz](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-linux-arm64.tar.gz), [cli.tar.gz](https://github.com/BatchRouter/ZipWiz/releases/latest/download/zipwiz-linux-arm64-cli.tar.gz) |

Also in the release: [install.sh](https://github.com/BatchRouter/ZipWiz/releases/latest/download/install.sh), [install.ps1](https://github.com/BatchRouter/ZipWiz/releases/latest/download/install.ps1), [SHA256SUMS](https://github.com/BatchRouter/ZipWiz/releases/latest/download/SHA256SUMS).

</details>

[Website](https://batchrouter.github.io/ZipWiz/) · [Downloads](https://github.com/BatchRouter/ZipWiz/releases) · [Docs](https://batchrouter.github.io/DocWiz/zipwiz/) · [Contribute](CONTRIBUTING.md)

![ZipWiz desktop opening Workshop-demo.zwz with three folders and Plan.txt selected](site/assets/zipwiz-desktop.png)

Browse an archive’s folders before choosing which files to extract. When you create an archive, ZipWiz samples your selection to estimate size and compression time. Choose **Quick** for less compression effort, **Standard** for a balance, or **Maximum** to spend more time on a potentially smaller archive.

<a id="create-your-first-archive"></a>

## Quick start

[Restore one file from a sample archive](https://batchrouter.github.io/ZipWiz/restore-one-file/). Download `Workshop-demo.zwz` and extract just `Plan.txt` with the desktop app or `zwz`. The first line should read “Meet at the workshop at 10:00.”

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

In builds with DesignWiz 0.9 or later, settings groups have borders by default. To hide them in ZipWiz and other compatible Wiz apps, turn off **Show settings borders** in [ShellWiz](https://batchrouter.github.io/ShellWiz/) under **Themes**.

The desktop app follows the palette selected in [ShellWiz](https://github.com/BatchRouter/ShellWiz) under **Personalization → Themes**. Changes apply while the app is open. Without a shared preference, or with **Use each app’s original colors** enabled, ZipWiz uses its own palette.

To choose the format and compression preset that new archives start with, open Settings in the desktop app (Ctrl+, or Command+, on Mac) and pick **Archive creation**.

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

To see changes in the window while you write them, use [live mode](https://github.com/BatchRouter/CoreWiz/blob/dev/AI/instructions/live.md) from CoreWiz.

## The Wiz family

Find files by name with [SearchWiz](https://batchrouter.github.io/SearchWiz/), review disk usage with [SpaceWiz](https://batchrouter.github.io/SpaceWiz/) and copy files with [CopyWiz](https://batchrouter.github.io/CopyWiz/). [McpWiz](https://batchrouter.github.io/McpWiz/) connects MCP clients to the Wiz command-line tools. [StartWiz](https://batchrouter.github.io/StartWiz/) provides the suite’s downloads and [CoreWiz](https://batchrouter.github.io/CoreWiz/) maintains shared Rust components and design guidance. [BatchRouter](https://batchrouter.com)

## License

Original ZipWiz code is licensed under Apache-2.0. Full packages include the independent 7-Zip backend with its own license and corresponding source. [License](LICENSE) · [Third-party notices](NOTICE)

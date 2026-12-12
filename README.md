# ZipWiz

ZipWiz is an open-source archive manager from [BatchRouter](https://batchrouter.com). Browse an archive in the desktop app, extract just the files you need, or use the standalone `zipwiz` command in a script. Both use the same Rust engine and the same portable `.zwz` format.

[Website and downloads](https://batchrouter.github.io/ZipWiz/) · [Latest release and checksums](https://github.com/BatchRouter/ZipWiz/releases/latest) · [Research and measurements](https://batchrouter.github.io/ZipWiz/research/) · [StartWiz](https://batchrouter.github.io/StartWiz/)

## Create your first archive

In the desktop app, choose your files or folders, select **Create**, and choose a destination. **Standard** is the default. **Quick** prioritizes creation time. **Maximum** spends more time looking for smaller output. The native archive estimate samples your files; file order, repetition, storage speed and CPU can change the final result.

```sh
zipwiz create photos.zwz Photos
zipwiz estimate Photos --preset maximum
zipwiz list photos.zwz
zipwiz test photos.zwz
zipwiz extract photos.zwz Restored
```

For recipients who need a conventional ZIP, use `zipwiz create photos.zip Photos`. For a password-protected native archive, use `zipwiz create private.zwz Documents --password` and enter the passphrase at the prompt. Run `zipwiz formats --json` for the capabilities of the installed build. [CLI reference](docs/cli.md) · [Desktop guide](docs/desktop.md) · [Formats and readers](docs/formats.md)

## Installation

Choose the desktop download for your operating system or the smaller CLI-only archive. Platform-specific instructions cover installation, file-manager commands and uninstalling. Each release includes SHA-256 checksums. [Downloads](https://batchrouter.github.io/ZipWiz/) · [Installation guide](docs/install.md)

## Updating and recovering archives

The desktop and CLI support adding, replacing and removing members of writable archives. Create a volume set when files must fit on smaller media. Generate recovery information before damage occurs if you want to reconstruct damaged bytes. Recovery writes a separate output and verifies it against the original digest. [Archive operations](docs/operations.md) · [Volumes and recovery limits](docs/recovery.md)

## Evidence and compatibility

The product benchmark records complete archive sizes, elapsed times, checksums and verified restores for the shipping CLI. The earlier ZipWiz research explored 80 Rust configurations and compared 53 external executable identities. Its experimental file formats and timings have their own results. [Product benchmark](docs/performance.md) · [Research provenance](docs/research.md) · [Portable reader fixtures](fixtures/) · [Native format specification](docs/zwz-format.md)

## Build from source

Install stable Rust, a native compiler and the platform build dependencies listed in the install guide. From this checkout:

```sh
cargo build --locked --release -p zipwiz-cli
cargo build --locked --release -p zipwiz-desktop
cargo test --locked --workspace --all-targets
```

Original ZipWiz code is licensed under Apache-2.0. Full desktop distributions include an independent 7-Zip backend with its own license and corresponding source. [License](LICENSE) · [Third-party notices](NOTICE) · [Contributing](CONTRIBUTING.md)

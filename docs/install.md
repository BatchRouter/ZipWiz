# Install ZipWiz

ZipWiz ships as a desktop app and a separate `zipwiz` command. Get the package for your operating system and processor from the [release downloads](https://github.com/BatchRouter/ZipWiz/releases/latest).

## Check the download

Download `SHA256SUMS` from the same release. Compare the hash of each downloaded file with the matching filename in the manifest. On Windows, use `Get-FileHash -Algorithm SHA256 .\filename`. On Linux, use `sha256sum filename`. On macOS, use `shasum -a 256 filename`.

## Windows

Choose x64 or ARM64 under **Settings → System → About → System type**. Use the `zipwiz-windows-x64-setup.exe` or `zipwiz-windows-arm64-setup.exe` download and open it to follow the setup wizard. Setup installs for your account, adds a Start menu entry and updates your user `PATH`. Open a new terminal to run `zipwiz`.

ZipWiz Windows downloads do not have a publisher code signature. Windows may identify their publisher as unknown when you open setup.

For a portable desktop app, extract the `-portable.zip` archive into a folder and open `zipwiz-desktop.exe`. Keep its companion files in that folder. The `-cli.zip` archive contains the standalone `zipwiz.exe`. Run it directly from the extracted directory or add that directory to your `PATH`.

Setup installs **Compress with ZipWiz** for files and folders and **Extract with ZipWiz** for supported archive extensions. On Windows 11, look in **Show more options**. ZipWiz groups calls from a normal Explorer selection into one desktop request. Large selections can be split when they exceed Windows command-line limits. Choose ZipWiz under **Open with** for `.zwz` files.

Remove the installed app under **Settings → Apps → Installed apps → ZipWiz**. Setup removes its shortcuts, Explorer entries and its own `PATH` entry. Remove a portable copy by deleting the folder you extracted.

## Linux

Use `uname -m` to choose x64 (`x86_64`) or ARM64 (`aarch64`). The x64 build uses Ubuntu 22.04 as its baseline. The ARM64 build uses Ubuntu 24.04 and glibc 2.39. Both DEB and RPM packages install the desktop app and CLI.

```sh
sudo apt install ./zipwiz-linux-x64.deb
sudo dnf install ./zipwiz-linux-x64.rpm
```

Run the one command for your package manager and replace `x64` with `arm64` when applicable. Launch **ZipWiz** from your applications menu. The full `.tar.gz` archive contains `zipwiz-desktop`, `zipwiz`, its backend and integration files. The `-cli.tar.gz` archive contains the standalone CLI and notices.

Nautilus actions require its Python extension loader (`python3-nautilus` on Debian-based distributions, `nautilus-python` on Fedora). Restart Nautilus after installing the loader and ZipWiz. Dolphin installs service menu entries for KDE 5 and KDE 6. The actions pass the selected local files or directories to ZipWiz together.

Remove native packages with `sudo apt remove zipwiz` or `sudo dnf remove zipwiz`. The package manager also removes its file-manager entries.

## macOS

ZipWiz supports Intel and Apple Silicon Macs on macOS 12 or later. Open the universal DMG or choose the matching `intel` or `apple-silicon` build, then drag `ZipWiz.app` into Applications. The architecture-specific `.tar.gz` downloads contain the same app bundle. The `-cli.tar.gz` downloads contain only `zipwiz` and its notices.

Open a `.zwz` archive in Finder to start extraction. For Quick Actions after using the DMG, create `~/Library/Services` if needed and copy the two `.workflow` bundles from the disk image’s **Finder Quick Actions** folder into it. They appear in Finder’s Quick Actions or Services menu. macOS also lets you enable Finder Quick Actions in System Settings. [Apple Finder Quick Actions guide](https://support.apple.com/guide/automator/use-quick-action-workflows-aut73234890a/mac)

The bundled CLI is at `/Applications/ZipWiz.app/Contents/MacOS/zipwiz` when installed system-wide. The app uses ad-hoc signing and has no Apple notarization. Gatekeeper may block the first launch. [Apple Gatekeeper guidance](https://support.apple.com/en-us/102445)

Remove a DMG-installed copy by moving `ZipWiz.app` to Trash. If you copied its Quick Actions into Services, remove those two `.workflow` files there as well.

## Downloaded installer for Linux and macOS

Download `install.sh` and `SHA256SUMS` from the release. Verify the downloaded script using the manifest, then run one of these commands. The installer chooses the architecture, verifies the downloaded package and installs for your account.

```sh
sh ./install.sh
sh ./install.sh --cli
sh ./install.sh --version v0.1.0
```

The full install adds desktop integration and links `zipwiz` into `~/.local/bin`. On macOS, the full installer uses `~/Applications` and adds the Finder Quick Actions. The `--cli` option installs the standalone command. Add `~/.local/bin` to your shell’s `PATH` if needed. Run `sh ./install.sh --uninstall` to remove files managed by the shell installer.

## Bundled 7-Zip support

Full packages include an upstream 7-Zip backend for the supported archive formats that need it. Its license and matching source are shipped beside the backend. A standalone CLI package can use a compatible `7z` or `7zz` executable installed on the system.

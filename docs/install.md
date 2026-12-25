# Install ZipWiz

ZipWiz ships as a desktop app and a separate `zwz` command. Get the package for your operating system and processor from the [release downloads](https://github.com/BatchRouter/ZipWiz/releases/latest).

## Install the CLI from source

Install current stable Rust and Cargo plus your platform's native build tools. Use the C++ Build Tools with a Windows SDK on Windows, the Xcode command line tools on macOS, or your distribution's C toolchain on Linux. Build and install the command from the published release tag.

```sh
cargo install --locked --git https://github.com/BatchRouter/ZipWiz.git --tag v0.3.10 zipwiz-cli
zwz --version
```

From a ZipWiz checkout you can run `cargo install --locked --path crates/cli`. Use `cargo uninstall zipwiz-cli` to remove a Cargo-installed CLI. Cargo installs the CLI and its built-in formats. Install a compatible full `7z` or `7zz` separately for the optional format handlers.

## Check the download

Download `SHA256SUMS` from the same release. Compare the hash of each downloaded file with the matching filename in the manifest. On Windows, use `Get-FileHash -Algorithm SHA256 .\filename`. On Linux, use `sha256sum filename`. On macOS, use `shasum -a 256 filename`.

## Windows

Choose x64 or ARM64 under **Settings → System → About → System type**. Use the `zipwiz-windows-x64-setup.exe` or `zipwiz-windows-arm64-setup.exe` download and open it to follow the setup wizard. Setup installs for your account, adds a Start menu entry and updates your user `PATH`. Open a new terminal to run `zwz`.

The ZipWiz Windows executables are unsigned. Windows may show an unknown publisher prompt when you open setup.

For a portable desktop app, extract the `-portable.zip` archive into a folder and open `zipwiz-desktop.exe`. Keep its companion files in that folder. The `-cli.zip` archive contains the standalone `zwz.exe`. Run it directly from the extracted directory or add that directory to your `PATH`.

This command in PowerShell checks the portable archive's SHA-256, puts it in `%LOCALAPPDATA%\Programs\ZipWiz` and adds that folder to your user `PATH`. It adds no Start menu entry and no Explorer actions. `-Version`, `-InstallDir` and `-NoPathUpdate` are described at the top of [install.ps1](../install.ps1).

```powershell
irm https://github.com/BatchRouter/ZipWiz/releases/latest/download/install.ps1 | iex
```

The [download page](https://batchrouter.github.io/ZipWiz/#download) displays the Scoop route when the StartWiz manifest points to a public release. It requires Scoop to be installed first.

Setup installs **Compress with ZipWiz** for files and folders and **Extract with ZipWiz** for supported archive extensions. On Windows 11, look in **Show more options**. ZipWiz groups calls from a normal Explorer selection into one desktop request. Large selections can be split when they exceed Windows command-line limits. Choose ZipWiz under **Open with** for `.zwz` files.

Remove the installed app under **Settings → Apps → Installed apps → ZipWiz**. Setup removes its shortcuts, Explorer entries and its own `PATH` entry. Remove a portable copy by deleting the folder you extracted.

## Linux

Use `uname -m` to choose x64 (`x86_64`) or ARM64 (`aarch64`). Both builds use Ubuntu 22.04 and glibc 2.35 as their baseline. ARM64 packages up to v0.3.7 need glibc 2.39, as in Ubuntu 24.04. Both DEB and RPM packages install the desktop app and CLI.

```sh
sudo apt install ./zipwiz-linux-x64.deb
sudo dnf install ./zipwiz-linux-x64.rpm
```

Run the one command for your package manager and replace `x64` with `arm64` when applicable. Launch **ZipWiz** from your applications menu. The full `.tar.gz` archive contains `zipwiz-desktop`, `zwz`, its backend and integration files. The `-cli.tar.gz` archive contains the standalone CLI and notices.

From v0.3.8, the AppImage is a single portable file with the desktop app, the CLI and the 7-Zip backend. It runs from your account without administrator rights. Make it executable and open it:

```sh
chmod +x zipwiz-linux-x64.AppImage
./zipwiz-linux-x64.AppImage
```

It uses the OpenGL and X11 or Wayland libraries of your desktop and the glibc versions above. On a system without FUSE, add `--appimage-extract-and-run` as the first argument. For the CLI, run `./zipwiz-linux-x64.AppImage zwz`, or link to the file under the name `zwz`, for example `ln -s "$PWD/zipwiz-linux-x64.AppImage" ~/.local/bin/zwz`. The AppImage does not add file-manager actions or register archive types. Use a native package or the shell installer for those. Delete the file to remove it.

Nautilus actions require its Python extension loader (`python3-nautilus` on Debian-based distributions, `nautilus-python` on Fedora). Restart Nautilus after installing the loader and ZipWiz. Dolphin installs service menu entries for KDE 5 and KDE 6. The actions pass the selected local files or directories to ZipWiz together.

Remove native packages with `sudo apt remove zipwiz` or `sudo dnf remove zipwiz`. The package manager also removes its file-manager entries.

## macOS

ZipWiz supports Intel and Apple Silicon Macs on macOS 12 or later. Open `ZipWiz-Setup.ewz` with [ExeWiz](https://batchrouter.github.io/ExeWiz/), or `zipwiz-macos-universal.pkg` to install for everyone on the Mac and use `zwz` in new terminals. You can also open the universal DMG or choose the matching `intel` or `apple-silicon` build, then drag `ZipWiz.app` into Applications. The architecture-specific `.tar.gz` downloads contain the same app bundle. The `-cli.tar.gz` downloads contain `zwz` and its notices.

Open a `.zwz` archive in Finder to start extraction. For Quick Actions after using the DMG, create `~/Library/Services` if needed and copy the two `.workflow` bundles from the disk image’s **Finder Quick Actions** folder into it. They appear in Finder’s Quick Actions or Services menu. macOS also lets you enable Finder Quick Actions in System Settings. [Apple Finder Quick Actions guide](https://support.apple.com/guide/automator/use-quick-action-workflows-aut73234890a/mac)

The bundled CLI is at `/Applications/ZipWiz.app/Contents/MacOS/zwz` when installed system-wide. The app is ad-hoc signed and unnotarized. Gatekeeper may block the first launch. [Apple Gatekeeper guidance](https://support.apple.com/en-us/102445)

Remove a copy from the DMG or the PKG by moving `ZipWiz.app` to Trash. The PKG also adds `/etc/paths.d/zipwiz`, which you can delete then. If you copied its Quick Actions into Services, remove those two `.workflow` files there as well.

## Downloaded installer for Linux and macOS

With curl installed, run the official installer for your account on Linux or macOS. It checks the downloaded package's SHA-256 before installing the desktop app and CLI.

```sh
installer=$(curl -q -fsSL --proto '=https' --proto-redir '=https' https://batchrouter.github.io/ZipWiz/install.sh) && [ -n "$installer" ] && sh -c "$installer" sh --version v0.3.10
```

The [verification commands](https://batchrouter.github.io/ZipWiz/#installer-verification) also check the installer itself against the release's pinned SHA-256 before running it. Use sha256sum on Linux or shasum on macOS.

Download `install.sh` and `SHA256SUMS` from the release. Verify the downloaded script using the manifest, then run one of these commands. The installer chooses the architecture, verifies the downloaded package and installs for your account.

```sh
sh ./install.sh
sh ./install.sh --cli
sh ./install.sh --version v0.3.10
```

The full install adds desktop integration and links `zwz` into `~/.local/bin`. On macOS, the full installer uses `~/Applications` and adds the Finder Quick Actions. The `--cli` option installs the standalone command. Add `~/.local/bin` to your shell’s `PATH` if needed. Run `sh ./install.sh --uninstall` to remove files managed by the shell installer.

## Open archives with ZipWiz by default

Each system keeps the choice of default app itself, so ZipWiz offers it in the system's own way.

- **Windows:** the installer's File types option is on by default. It makes ZipWiz the default for ZIP, 7z, RAR, TAR, GZ, BZ2, XZ, ZST and `.zwz` files, unless you have already chosen another app for a type. To confirm every type at once, tick Confirm ZipWiz in Windows Default apps on the last page of the installer.
- **macOS:** the app declares these archive types, so it appears under Open With.
- **Linux:** add `--default-app` to the shell installer command. An AppImage or an extracted `.tar.gz` is not registered with the system, so it cannot be made the default.
- **Every system:** in ZipWiz, choose View > Make ZipWiz the default for archives. On Windows, this opens Default apps, where you choose Set default.

## Bundled 7-Zip support

Full packages include an upstream 7-Zip backend for the supported archive formats that need it. Its license and matching source are shipped beside the backend. A standalone CLI package can use a compatible `7z` or `7zz` executable installed on the system.

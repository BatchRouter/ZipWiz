# Compression software landscape for ZipWiz

Survey date **12 December 2026 UTC**. The survey identified **74 named archive, compression and extraction programs and program families** with publisher or distribution documentation, including **34 priority choices** for ZipWiz interoperability or performance testing. The [machine-readable catalog](software-catalog.json) records the entry-level package keys, counts, platform, distribution, formats, backend, and sources. [Open the benchmark scorecard](benchmarks.html) for actual program and profile receipts.

| Scope | Count |
| --- | ---: |
| OS and shell integrations | 3 |
| Desktop archive products | 15 |
| Command-line archive tools | 18 |
| Stream compressors and recompressors | 27 |
| Specialist compressors, disk image tools and backups | 11 |
| **Documented total** | **74** |

This is a lower bound under the survey definition. A worldwide count would need a shared registry covering closed commercial software, OS shell components, distro and store packages, unpublished internal tools, historical ports, browser services and specialized compressors. Even within public catalogs, one product can have multiple packages, source trees, executable names and platform editions. The sample starts from commonly encountered desktop workflows and format-defining tools, then adds documented CLI variants, legacy decoders and specialist programs relevant to the tested workloads. Browser and HTTP features, bare libraries, file formats, tuning presets and internal lab profiles fall outside the program count.

## Counting rules

- Count one separately distributed application, CLI project or meaningful OS integration per row. Group its executables, writer and decoder aliases, packaging schemes and platform editions. For example, Info-ZIP combines Zip and UnZip, WinRAR includes RAR and its companion UnRAR, and gzip includes gunzip and zcat.
- The 7-Zip entry includes 7z, 7zz, 7za and 7zr. The survey groups the historical p7zip port in the same family. The SDK’s independently distributed lzma_alone CLI gets its own row and shares the 7-Zip codec lineage. NanaZip and PeaZip count as user-facing applications with distinct releases and integration. Their results can overlap 7-Zip profiles.
- GNU tar and libarchive's bsdtar have separate implementations and rows. Windows tar.exe can be a bsdtar build. A filtered TAR can use a linked codec or a separate executable. Keep those cases explicit in the performance receipt. Apply the same rule to the KDE, GNOME and MATE archive frontends.
- Decoders such as The Unarchiver, Lhasa, lunzip and cabextract qualify for compatibility and extraction comparisons. Backup repositories such as BorgBackup and restic, disk images such as SquashFS and WIM, and content-specific tools such as OxiPNG and OpenZL use their own workload group. Their features and metadata change the size denominator and restore behavior. [Product compatibility and benchmark definitions](product-compatibility.md)

## Public popularity signals

The catalog has eligible package-feed evidence for **58 of 74** entries and **28 of 34** priority entries. Within the selected programs, 52 match eligible Debian packages, 40 match eligible Homebrew formulae and 6 match Homebrew casks. These sets overlap. These package feeds omit most Windows downloads and app-store channels. PeaZip publishes cross-platform downloads, NanaZip publishes Store and portable releases, and Bandizip has Windows distribution and macOS App Store editions. Windows File Explorer, Finder and the PowerShell Archive module qualify through platform availability. [PeaZip downloads](https://github.com/peazip/PeaZip/releases) · [NanaZip distribution](https://github.com/M2Team/NanaZip) · [Bandizip macOS distribution](https://www.bandisoft.com/bandizip.mac/help/edition-comparison/)

| Signal and exact snapshot | Meaning and sampling bias |
| --- | --- |
| Debian Popcon all binary packages, 12 December release of the file at 14:13:27 UTC. Debian reports 299,786 considered submissions. | Package presence among opt-in reporting systems. Essential packages, dependencies, distro choices, installed-but-unused packages and transitional packages can raise counts. Package counts can overlap on one system. The catalog also retains Popcon's activity votes as a separate field. [Popcon report and methods](https://popcon.debian.org/) · [Raw binary package data](https://popcon.debian.org/by_inst.gz) |
| Homebrew Core 365-day install-on-request JSON, 12 December 2025 to 12 December 2026, 94,826,861 reported events across the feed. | Explicit formula installation attempts, including upgrades, reinstalls and CI requests. The category excludes dependency-only requests. Homebrew users can opt out. The feed covers Homebrew Core installations across its supported platforms. [Homebrew analytics method](https://docs.brew.sh/Analytics) · [Core formula JSON](https://formulae.brew.sh/api/analytics/install-on-request/homebrew-core/365d.json) |
| Homebrew Cask 365-day official cask JSON, same period, 26,591,143 reported events across the feed. | Reported cask installs with upgrades and reinstalls. It omits built-in copies and only sees the Homebrew channel. The WinZip cask, for example, captures the Mac cask channel. [Cask analytics definitions](https://formulae.brew.sh/analytics/cask-install/365d/) · [Official cask JSON](https://formulae.brew.sh/api/analytics/cask-install/homebrew-cask/365d.json) · [WinZip cask](https://formulae.brew.sh/cask/winzip) |

The units support comparisons inside each feed. A worldwide market-share estimate would require unique installation or active-use figures across all vendors and OS distributions, including their bundled copies and overlapping channels. For example, the Debian sample reports gzip at 299,682, zstd at 255,770 and the 7zip binary package at 102,442. Homebrew's independent sample reports xz at 617,433 explicit attempts, gnu-tar at 301,248 and sevenzip at 135,035. Keka's stable cask recorded 45,918 events while The Unarchiver app recorded 22,755. Each number describes its own package and channel. Mixed-use packages such as BusyBox, where the install covers every applet, are marked and excluded from the comparable evidence totals. [Keka cask](https://formulae.brew.sh/cask/keka) · [The Unarchiver cask](https://formulae.brew.sh/cask/the-unarchiver)

### Reproduce the sample

The catalog stores the HTTP Last-Modified header, retrieval time in UTC and SHA-256 of each original response payload. Download the three linked feeds and compare their hashes with the catalog if reproducing this exact snapshot. Official endpoints rotate. The catalog preserves the selected rows when the current endpoints advance.

1. Decompress the Debian gzip response. After the header, take the binary package name, rank, installation count and vote count from each whitespace-delimited detail line. Join exact names against catalog packageKeys.debian.
2. In each Homebrew official-tap JSON read the formulae object. For each configured formula or cask token, sum the integer count fields of its rows after removing commas, including option rows for that token. Keep a second token or historic package as its own evidence row. Missing keys remain absent.
3. The priority table shows the largest recorded token for each program in each feed as a reading aid. Use the catalog for companion binary packages such as rar versus unrar, old p7zip packages, and the Keka beta cask. Re-run the same extraction on fresh inputs for a new dated snapshot. [Homebrew JSON grouping specification](https://formulae.brew.sh/docs/api/)

## The 34 priority programs

The choices cover three distinct kinds of reach. OS and shell integrations establish defaults that many users can reach without installing another product. Desktop programs cover commercial and open-source workflows, file-manager integration, and format-defining vendor applications. CLI projects cover packages that show strong reach in one or more samples, plus lower-reach controls for fast or dense implementations such as Zopfli, lbzip2 and LZFSE. The table follows workflow order. A dash means that the selected feeds yielded no compatible datum for that program.

| Program | Why included | Debian installations | Homebrew formula attempts | Homebrew cask installs |
| --- | --- | ---: | ---: | ---: |
| [Windows File Explorer](https://support.microsoft.com/en-us/windows/experience/storage-filemanagement/zip-and-unzip-files) | Windows built-in | — | — | — |
| [Finder / Archive Utility](https://support.apple.com/guide/mac-help/zip-and-unzip-files-and-folders-on-mac-mchlp2528/mac) | macOS built-in | — | — | — |
| [PowerShell Archive module](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.archive/compress-archive) | PowerShell ZIP interface | — | — | — |
| [WinRAR / RAR](https://www.win-rar.com/products-winrar.html) | RAR writer and reader | 14,321 (unrar) | — | 38,834 (rar) |
| [WinZip](https://www.winzip.com/en/learn/file-formats/) | ZIP/ZIPX compatibility | — | — | 648 (winzip) |
| [7-Zip](https://www.7-zip.org/) | 7z reference and ZIP writer | 102,442 (7zip) | 135,035 (sevenzip) | — |
| [PeaZip](https://github.com/peazip/PeaZip) | Cross-platform frontend and PEA writer | — | — | — |
| [Bandizip](https://www.bandisoft.com/bandizip/) | Windows/macOS multi-format GUI | — | — | — |
| [Keka](https://www.keka.io/en/) | macOS writer, Finder integration | — | — | 45,918 (keka) |
| [NanaZip](https://github.com/M2Team/NanaZip) | Modern Windows 7-Zip derivative | — | — | — |
| [The Unarchiver](https://theunarchiver.com/) | Mac and XADMaster extraction | 40,185 (unar) | 56,370 (unar) | 22,755 (the-unarchiver) |
| [Ark](https://apps.kde.org/ark/) | KDE archive workflow | 34,046 (ark) | — | — |
| [File Roller](https://gitlab.gnome.org/GNOME/file-roller) | GNOME archive workflow | 78,811 (file-roller) | — | — |
| [Engrampa](https://github.com/mate-desktop/engrampa) | MATE archive workflow | 11,079 (engrampa) | — | — |
| [Xarchiver](https://github.com/ib/xarchiver) | Lightweight GTK workflow | 30,191 (xarchiver) | — | — |
| [Info-ZIP](https://infozip.sourceforge.net/) | Common ZIP round trips | 220,956 (unzip) | 41,680 (unzip) | — |
| [libarchive command-line tools](https://www.libarchive.org/) | Widely bundled bsdtar family | 4,510 (libarchive-tools) | 30,435 (libarchive) | — |
| [GNU tar](https://www.gnu.org/software/tar/) | Linux TAR baseline | 299,697 (tar) | 301,248 (gnu-tar) | — |
| [GNU cpio](https://www.gnu.org/software/cpio/) | CPIO and Linux package reach | 299,451 (cpio) | 681 (cpio) | — |
| [GNU gzip](https://www.gnu.org/software/gzip/) | Linux GZIP baseline | 299,682 (gzip) | 5,013 (gzip) | — |
| [pigz](https://zlib.net/pigz/) | Parallel GZIP | 75,474 (pigz) | 30,057 (pigz) | — |
| [Zopfli CLI](https://github.com/google/zopfli) | Dense Deflate control | 167 (zopfli) | 641 (zopfli) | — |
| [XZ Utils](https://tukaani.org/xz/) | Reference XZ/LZMA | 294,261 (xz-utils) | 617,433 (xz) | — |
| [bzip2](https://sourceware.org/bzip2/) | Reference BZIP2 | 291,797 (bzip2) | 12,128 (bzip2) | — |
| [Parallel bzip2](https://launchpad.net/pbzip2) | Parallel BZIP2 | 9,032 (pbzip2) | 507 (pbzip2) | — |
| [lbzip2](https://github.com/kjn/lbzip2) | Threaded BZIP2 | 1,496 (lbzip2) | 186 (lbzip2) | — |
| [lzip](https://www.nongnu.org/lzip/lzip.html) | Reference LZIP | 11,134 (lzip) | 2,613 (lzip) | — |
| [plzip](https://www.nongnu.org/lzip/plzip.html) | Parallel LZIP | 18,237 (plzip) | 249 (plzip) | — |
| [Zstandard](https://github.com/facebook/zstd) | Reference Zstandard | 255,770 (zstd) | 135,476 (zstd) | — |
| [LZ4](https://github.com/lz4/lz4) | Fast stream and HC profiles | 7,077 (lz4) | 16,948 (lz4) | — |
| [Brotli](https://github.com/google/brotli) | Reference Brotli | 1,024 (brotli) | 11,698 (brotli) | — |
| [lzop](https://www.lzop.org/) | Fast legacy LZO stream | 38,205 (lzop) | 480 (lzop) | — |
| [ncompress](https://github.com/vapier/ncompress) | Unix compress legacy compatibility | 3,191 (ncompress) | 83 (ncompress) | — |
| [LZFSE reference CLI](https://github.com/lzfse/lzfse) | Apple reference CLI | — | 745 (lzfse) | — |

## What the comparison can claim

The benchmark scorecard derives timing coverage from verified runnable program receipts. A command invoking RAR, NanaZip, Bandizip or PEA establishes the tested command-line workflow of the corresponding family. A GUI workflow earns separate coverage when the receipt exercises that GUI or its own documented batch entry point. Credit a desktop product only when its own interface is present in the receipt. A codec linked into tar, 7-Zip or ZipWiz is shown as backend use where the receipt identifies it, while a separately invoked codec tool counts as one executed program. Decode-only coverage is scoped to the exercised direction. The priority catalog is the fixed denominator for coverage calculations, and the wider catalog includes valid secondary baselines outside it. [Verified benchmark scorecard](benchmarks.html) · [Workflow and format acceptance](product-compatibility.md)

The completed receipts exercise **30 of the 34 priority catalog entries directly**. Twenty-eight have a verified create-and-restore workflow and two have verified extraction only. The Explorer compressed-folder shell provides one additional verified priority workflow. Three priority products await their native or installed environment. Across the wider catalog, all **53 executable labels** in the scorecard match **52 catalog entries**, including the snzip and LZHAM reference CLI source builds. The bsdtar and bsdcpio commands share one libarchive entry. Each coverage result denotes at least one verified measured workflow. [Linked catalog and coverage](software.html)

### Access limits for priority products

- **Finder / Archive Utility and Keka** need a native macOS test host to exercise their own supported workflows. Keka's terminal mode runs inside the Mac app bundle. The Windows and Linux lanes provide independent ZIP/7z/TAR evidence. [Apple Finder workflow](https://support.apple.com/guide/mac-help/zip-and-unzip-files-and-folders-on-mac-mchlp2528/mac) · [Keka terminal documentation](https://github.com/aonez/Keka/wiki/Terminal-support)
- **WinZip** requires the installed product to use its vendor CLI add-on, which lists WinZip 17 or later. The Windows benchmark had access to standalone or in-box workflows. WinZip stays in the priority catalog for ZIP/ZIPX interoperability, with timing coverage awaiting an installed evaluation. [WinZip CLI prerequisites](https://www.winzip.com/en/download/command-line/)
- **The Unarchiver** has a portable decoder workflow through unar. Native Mac application timing needs a Mac test host. **Xarchiver** uses noninteractive extraction in the Linux lane. Its documented create command prompts for an archive name. **Windows File Explorer** is exercised through its compressed-folder COM interface, so its ZIP timings describe that scripted path. [The Unarchiver](https://theunarchiver.com/) · [Xarchiver sources](https://github.com/ib/xarchiver) · [Microsoft archive support](https://support.microsoft.com/en-us/windows/experience/storage-filemanagement/zip-and-unzip-files)

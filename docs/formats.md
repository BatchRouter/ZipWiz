# Archive formats

ZipWiz identifies supported archives by content. For creation it uses the requested format, including when a staged archive has a temporary filename. The CLI and desktop report capabilities for the current machine. Extracting a selected directory includes its descendants. Testing reads and verifies the whole archive using the integrity checks the format provides.

| Format | Create | List, test and extract | Password support |
|---|---|---|---|
| ZIP | Built in, Store or Deflate | Built in | Reads WinZip AES and legacy ZipCrypto. Creates WinZip AES-256. ZIP filenames remain visible. |
| 7z | Built in, per-file LZMA2 blocks | Built in, including supported solid and filtered archives | Built-in 7z AES-256 with encrypted headers on creation. |
| TAR | Built in | Built in | — |
| TAR + gzip, bzip2, xz, Zstandard | Built in | Built in | — |
| Single-file gzip, bzip2, xz, Zstandard | Built in | Built in | — |
| RAR and RAR5 | RAR5 with an available RAR CLI and full 7-Zip for verification | Plain archives through a full 7-Zip CLI | — |
| CAB, ISO 9660, CPIO, AR and DEB | — | Through a full 7-Zip CLI with the corresponding handler | — |
| ARJ, LHA, WIM, XAR, RPM and DMG | — | Through a full 7-Zip CLI with the corresponding handler | — |

These are archive handlers, so individual variants need compatible codecs and member types. Ordinary ZIP creation uses Deflate for levels 1–9 and Store at explicit level 0. The ZIP reader also enables the library's common legacy and modern ZIP compression methods. The 7z writer uses LZMA2, bounds its dictionaries according to level and input size, and writes each file separately. Passwords for built-in formats stay in process. WinZip AES and 7z AES have different integrity and filename protection properties. [ZIP library codec support](https://docs.rs/crate/zip/9.9.0) · [7z library](https://docs.rs/sevenz-rust2/0.28.0) · [7z format](https://www.7-zip.org/7z.html)

Gzip supports the embedded basename when present. Single-file bzip2, xz, and Zstandard streams derive the restore name from the archive filename. TAR aliases include `.tgz`, `.tbz2`, `.txz`, and `.tzst`. An all-zero decoded prefix is ambiguous between an empty TAR and ordinary binary data. A recognized compound TAR suffix selects the empty-TAR interpretation. Multi-file inputs require an archive container such as TAR, ZIP, or 7z. [Gzip format](https://www.rfc-editor.org/rfc/rfc1952.html) · [XZ format](https://tukaani.org/xz/xz-file-format.txt) · [Zstandard format](https://www.rfc-editor.org/rfc/rfc8878.html)

## Editing an existing archive

The engine can stage and rebuild ordinary ZIP, 7z, TAR, and filtered TAR archives. Entries keep their relative names, file data, and supported modification time and permissions. ZIP and 7z write modification time at 100 ns precision. TAR records whole seconds. On Unix, these formats restore ordinary permission bits, including executable files. Directory restores retain owner traversal and reading so staging can be safely enumerated. On Windows, archives with Unix permission bits that cannot survive a rebuild are refused for editing.

Edits can re-encode unchanged entries. ZIP and 7z accept their supported uniform protection with the existing password. Mixed protection, legacy ZIP encryption for editing, and 7z with a different filename protection policy are refused. The gate also rejects unsupported ZIP comments and extra fields, TAR owner and extended metadata, outer gzip metadata, and 7z access/creation timestamps or unsupported attributes. Optional vendor formats and single-file streams have no editing path. [ZIP timestamp field documentation](https://docs.rs/zip/9.9.0/zip/extra_fields/index.html)

## Optional tools

The full official 7-Zip executable and its supporting files can be installed from the vendor. ZipWiz first uses an explicitly configured absolute `ZIPWIZ_7Z` path, then its packaged helper, then an installed `7z` or `7zz`. The packaged helper can live beside the executable under `backends/7zip`, under `/usr/lib/zipwiz/7zip` on Linux, or in the macOS app's `Contents/Resources/7zip` directory, with optional `intel` and `apple-silicon` subdirectories. On Windows, the installed fallback includes normal Program Files locations. The application probes advertised handlers. Standalone `7za` lacks handlers needed for the broad read-only compatibility lane. [Official 7-Zip download](https://www.7-zip.org/download.html)

RAR creation uses the user's separate RAR CLI installation subject to the vendor's license. Configure an absolute `ZIPWIZ_RAR` path to that executable, or install it in a normal WinRAR location or on `PATH`. ZipWiz creates RAR5 archives from private staged copies and never passes a password on an external command line. The separate RAR writer is a user-installed dependency. RAR and WinRAR are RARLAB products. [Official RAR download](https://www.rarlab.com/download.htm) · [RAR format documentation](https://www.rarlab.com/technote.htm)

## Restore boundaries

The engine passes an empty private destination. The backend validates portable relative names and rejects duplicate or conflicting entries, links, special files, and unsupported records. External extraction retrieves one validated member at a time through stdout. Only ZipWiz opens output files, using exclusive creation. The external reader needs a full readable archive and its own supported methods. Encrypted, split, or linked external archives may require their native tools. Ownership, access time, creation time, ACLs, and special filesystem objects are outside the regular-file restore contract.

The standalone xz reader caps decoder memory at 256 MiB. The 7z reader has a limit of 1 GiB for the file list and for each decoder, and the decoders of one block can use at most 4 GiB together. The file list has room for more than a million files. The standalone Zstandard reader caps frame window size at 128 MiB. The TAR reader accepts up to 16 MiB of long-name and PAX records for one member. An archive can name at most 1,000,000 folders that have no entry of their own, and all its member names together can take at most 512 MiB. The external inventory is limited to 64 MiB of UTF-8 output. Paths and file data are checked before the engine publishes staged results.

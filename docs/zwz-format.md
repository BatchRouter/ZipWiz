# ZipWiz native format version 1

A native archive is a single binary `.zwz` file. Its first eight bytes are `5a 57 5a 1a 42 52 01 0a`. The seventh byte is the format version. The ninth byte is the envelope tag.

| Envelope tag | Body |
| --- | --- |
| 0 | Plain native body |
| 1 | Binary age v1 passphrase file whose plaintext is the native body |

The age envelope starts immediately after the tag. ZipWiz uses the Rust age library to generate random salts, file keys and nonces. Age authenticates the header and encrypts the payload in ChaCha20-Poly1305 chunks. ZipWiz writes scrypt with `log2(N) = 17` and bounds accepted work factors at 18. The age header and payload nonce must fit in 64 KiB. A valid passphrase envelope can be passed independently to an age reader after removing the nine-byte ZipWiz prefix. Its decrypted result is the native body. [age v1 specification](https://age-encryption.org/v1) · [Rust age library](https://docs.rs/age/0.13.0/age/)

## Native body

Integers in the fixed-size header are unsigned little-endian. The body ends at the end of the declared compressed stream.

| Bytes | Field |
| ---: | --- |
| 1 | Codec tag |
| 8 | Size of the decoded, unfiltered file table and file data |
| 8 | Compressed stream size |
| 32 | BLAKE3 of the decoded, unfiltered file table and file data |
| Variable | Exactly one compressed stream |

| Codec tag | Stored representation |
| --- | --- |
| 1 | A Zstandard frame containing the complete unfiltered table and file data |
| 2 | An XZ stream containing the complete unfiltered table and file data |
| 3 | A Zstandard frame containing a four-byte table size, that many bytes of the unfiltered table, and the numeric block representation of one nonempty file |
| 4 | One byte of PPMd model order (2–64), the model memory in MiB as a four-byte little-endian integer (1–1024), then a PPMd variant H stream with an end marker containing the complete unfiltered table and file data |

Readers released before codec 4 report it as an unknown codec. Decoding codec 4 needs as much memory as the stated model size; the reader refuses archives that state more than 1,024 MiB.

The reader checks the stated sizes, frame end, body end and BLAKE3. With the password envelope enabled, these fields are also authenticated by age. For a plain archive, BLAKE3 detects corruption. It carries no signer identity.

## File table and file data

The unfiltered body starts with an unsigned LEB128 value. A value from 0 through 1,000,000 is the entry count for a classic table. Classic entries have no attribute fields. Value 1,000,001 marks the metadata-bearing table used for new archives. It is followed by the entry count as unsigned LEB128 and a shared epoch in UTC whole seconds relative to the Unix epoch, encoded as ZigZag unsigned LEB128. Each entry has these fields in order.

1. Shared UTF-8 byte prefix length with the previous entry name. The first entry has a zero prefix.
2. UTF-8 name suffix byte length, followed by that suffix. The combined name must be valid UTF-8.
3. An unsigned LEB128 descriptor. Low bits `00` are a regular file, and the remaining bits are its size in bytes. Low bits `01` are a reference, and the remaining bits are the zero-based index of an earlier non-directory entry. The full value `2` is a directory. Other values are reserved.
4. For a metadata-bearing table, a flags byte after the descriptor. Bit 0 adds a ZigZag unsigned LEB128 signed modification-time delta from the shared epoch. Deltas and epoch arithmetic use wrapping signed 64-bit values. Bit 1 adds an unsigned LEB128 fractional nanosecond value between 1 and 999,999,999 and requires bit 0. Bit 2 adds an unsigned LEB128 Unix permissions value from `0` through `0777`. Integers appear in that order. The other flag bits are reserved.

LEB128 encodings use the shortest available representation. The data section after the table contains the bytes of each ordinary regular file, in table order. Referenced files use the exact bytes and size of their earlier target. Explicit directories and zero-length files are represented in the table. Paths use forward slashes and directory names omit the trailing slash. The reader rejects incompatible names, traversal components, conflicts with portable directory spellings, and conflicting file and directory names. It returns names as stored. ZipWiz restores regular-file bytes and explicit directories. Each entry can carry its own modification time and ordinary Unix permission bits, including different attributes for referenced copies of the same file. Times are stored at nanosecond resolution and are limited by the destination filesystem. On Unix, extraction applies the stored permission bits and strips special mode bits. Windows restores timestamps. Explicit directory attributes are applied after their children. Ownership, access time, creation time, extended attributes and link identity are outside the format.

### Numeric blocks

Codec 3 applies when one nonempty file comprises complete 16-byte records, with four little-endian 32-bit lanes. Other entries may describe directories or empty files. Each block contains 256 KiB of original bytes, except for a shorter final block of complete records. Within a block, lanes are encoded in lane order. Each lane begins with a zero predictor. A value is represented by its wrapping 32-bit difference from the previous value, ZigZag encoded, then stored as canonical unsigned LEB128. Each block has a four-byte little-endian length for this encoded representation. The original size determines exactly how many records to recover and how many blocks follow. The digest covers the original interleaved file bytes together with the original table.

## Presets

- **Quick** uses Zstandard level 1 on path-ordered entries.
- **Standard** uses Zstandard level 3 on path-ordered entries.
- **Maximum** groups entries by case-insensitive ASCII filename extension, then path, and uses exact whole-file references. It then picks the codec from eight evenly spaced 128 KiB samples of the deduplicated data:
  - when at least 95% of the sampled bytes look like text, PPMd variant H (codec 4) at order 48, with a model of 64 bytes per payload byte, between 16 MiB and 1 GiB;
  - when fewer than 60% do, LZMA2 (codec 2);
  - otherwise, whichever codec makes the samples smaller.
  
  LZMA2 is a linked liblzma encoder at extreme level 9 with positional context bits set to zero; its dictionary is sized to the payload, from 4 KiB to 32 MiB. An explicit level always selects LZMA2 at that level. [liblzma compression options](https://docs.rs/liblzma/0.4.9/liblzma/stream/struct.LzmaOptions.html) · [ppmd-rust](https://crates.io/crates/ppmd-rust)

An explicit codec level overrides the ordinary level. Zstandard levels range from −7 through 22 and Maximum LZMA2 levels from 0 through 9. Standard and Maximum sample up to 64 KiB from each of the beginning, middle and end of an eligible numeric file. The numeric representation must pass its own filter threshold and produce a sample at least 10% smaller than the preset's ordinary codec at every sampled location. The numeric frame uses the Standard Zstandard level or level 16 for Maximum. The choice is stored in the codec tag for future decoding.

## Limits and staging

- An archive may contain up to 1,000,000 entries. The encoded file table and the combined bytes of expanded member names each have a 64 MiB limit. A member name may use at most 32,768 bytes.
- The unfiltered table and file bytes may total up to 64 GiB. Extracted file bytes, including referenced copies, have their own 64 GiB limit. The complete archive has a 65 GiB limit.
- Decompression bounds the Zstandard window and the XZ decoder working memory at 128 MiB, and PPMd model memory at 1,024 MiB. Numeric filtering uses one bounded block at a time.
- Encoding writes through a compressed spool. Maximum also uses a temporary data spool to compare candidate duplicates byte for byte. These spools sit beside the new archive. Reading verifies the entire decoded body, which is held in memory up to 512 MiB. A larger one goes to a spool beside the extracted files, or beside the archive when nothing is extracted. A spool moves to the system's temporary folder when its disk is full or cannot hold a file of that size. Spools are not encrypted, so for an archive with a password only extraction writes one outside the temporary folder. Listing and testing use that same verification path. Extraction starts writing only after the payload and table have passed verification.
- Creation publishes to a new path from an adjacent temporary file. The public engine determines overwrite behavior. Extraction targets an empty private engine staging directory. This keeps incomplete output out of an existing destination when I/O fails.


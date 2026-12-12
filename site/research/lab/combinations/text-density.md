# Text density pilot

This compares reversible ASCII text layouts with native 7-Zip archives on two public inputs. Silesia Dickens is the complete 10,192,446-byte file from the Windows finals. The other input is the first 4,194,304 bytes of the SHA-256-verified enwik8 file, stored as `enwik8-prefix`. It is a separate input from full enwik8. [Dickens fixture manifest](results/fixtures.json), [enwik8 source manifest](results/scale-fixtures.json)

## Settings

| Profile | Complete output |
| --- | --- |
| Native LZMA2-9 | Original file in a 7z archive using LZMA2 level 9 |
| Native PPMd 16 MiB, order 6 | Original file in a 7z archive using PPMd |
| Native PPMd 128 MiB, order 12 | Original file in a 7z archive using PPMd |
| Case layout + PPMd | The Rust case layout streams within one 7z archive using PPMd 128 MiB, order 12 |
| Word layout + PPMd | The Rust case and trained word-token layout streams within one 7z archive using PPMd 128 MiB, order 12 |

Both Rust layouts lowercase ASCII words and record their original case separately. The case stream packs lowercase, initial capital, all capitals and mixed case into two-bit modes. Mixed-case words carry a letter mask. The word layout also selects up to 2,048 repeated lowercase words or words followed by a space. It assigns shorter tokens to the first 96 entries and stores the entire learned dictionary in the archive. Byte escapes distinguish literal high bytes from word-token codes. The release Rust tests cover all 256 byte values, mixed case, both token widths and malformed metadata or streams.

The two layouts use the same external 7-Zip PPMd backend as the native order-12 control. Their output sizes cover the entire 7z archive, including the original filename, byte count, word count, dictionary, transformed body and case flags. Restoring one of these archives takes both 7-Zip extraction and the Rust inverse. The pilot has separate case flags and a small dictionary learned per file. The published Word Replacing Transformation uses additional techniques such as specialized codeword mappings, shorter-word matching, q-gram replacement and end-of-line coding. The measurements here cover the two implemented layouts and their specified codecs. [Skibiński, Grabowski and Deorowicz, *Revisiting dictionary-based compression*](https://sun.aei.polsl.pl/~sdeor/pub/sgd05.pdf)

## Results

Native PPMd at 128 MiB and order 12 wrote the smallest complete archive for both inputs. Relative to that matched control, the case layout increased Dickens by 4.44% and the enwik8 prefix by 3.91%. Adding the word dictionary reduced those increases to 2.11% and 3.84%. Both layouts produced smaller archives than native LZMA2-9, so that comparison alone would overstate the benefit of preprocessing.

| Profile | Dickens bytes | Pack / restore (s) | enwik8 prefix bytes | Pack / restore (s) |
| --- | ---: | ---: | ---: | ---: |
| Native LZMA2-9 | 2,831,095 | 5.989 / 0.112 | 1,181,113 | 1.457 / 0.062 |
| Native PPMd 16 MiB, order 6 | 2,341,426 | 0.812 / 0.756 | 1,048,033 | 0.426 / 0.406 |
| Native PPMd 128 MiB, order 12 | **2,328,322** | 2.091 / 2.082 | **1,019,899** | 0.664 / 0.689 |
| Case layout + PPMd | 2,431,694 | 2.186 / 2.414 | 1,059,813 | 0.828 / 0.922 |
| Word layout + PPMd | 2,377,353 | 1.897 / 1.704 | 1,059,046 | 0.730 / 0.662 |

The earlier broad sweep's native PPMd result for Dickens was 2,341,442 bytes. The equivalent lower-memory setting here used 2,341,426 bytes with timestamps disabled. Increasing the native PPMd settings improved size by 0.56% on Dickens, while both pack and restore took longer. The 30 trials all restored exactly. [Earlier Windows archive profiles](archive-profiles.md), [this pilot's medians and ranges](results/text-density-summary.csv)

An untimed member inspection reproduced the exact Dickens archive hashes. The word layout cut the compressed body by 86,134 bytes relative to native PPMd. Its separately compressed case stream used 127,960 bytes, its dictionary and metadata used 7,122 bytes, and its container used 189 bytes. With those other components fixed, the case stream would need to fit in at most 78,928 bytes to beat the native archive. [Member-size inspection](results/text-density-member-sizes.json)

## Verification and reproducibility

The runner pins one logical CPU and uses one warm-up and two measured trials per case and profile. It times all native pack and restore subprocesses, including layout encoding and decoding. Each trial uses fresh scratch directories. The runner checks the 7z signature and verifies the entire restored regular-file tree by path, size and SHA-256. All profiles disable 7z timestamp fields and use a single thread and non-solid coding. Native PPMd compresses the original file as one member. The layouts put the body, case stream and metadata in three members of the same archive.

[Raw trials](results/text-density.csv), [verified medians](results/text-density-summary.csv), [fixture identities and exact commands](results/text-density-host.json)

```powershell
cargo build --locked --release --manifest-path research/zipwiz/combinations/text-density/Cargo.toml
python research/zipwiz/combinations/text_density.py `
  --sevenzip $pinned7zaExecutable --transform $releaseTextDensityExecutable `
  --dickens $dickensCaseFolder --dickens-manifest research/zipwiz/combinations/results/fixtures.json `
  --enwik8 $enwik8CaseFolder --enwik8-manifest research/zipwiz/combinations/results/scale-fixtures.json `
  --scratch $scratch --results $newResultsFolder --core 10
```

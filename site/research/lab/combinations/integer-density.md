# Four-channel integer density pilot

The pilot tests whether lossless, channel-wise integer predictors and packing can improve on byte-lane filters. It uses the same published Hamburg weather projection and separate synthetic numeric fixture from the combination screen. Both contain fixed 16-byte records with four little-endian 32-bit words. The reader restores every source bit, including values that wrap or encode missing observations. [Hamburg source and projection](validation_fixtures.md#deutscher-wetterdienst-observations) · [Synthetic telemetry](fixtures.md)

| Recipe | Bytes sent to the codec |
|---|---|
| Plain Zstd16 | Original interleaved file |
| Δ + varint + Zstd16 | Per-channel wrapping first differences, ZigZag and unsigned base-128 varints |
| Δ + bitpack + Zstd16 | Per-channel wrapping first differences, ZigZag and one fixed bit width per block |
| Δ + patched bitpack + Zstd16 | The same first difference and ZigZag, with an optional low-bit payload and outlier records per block |
| Δ² + patched bitpack + Zstd16 | The same packing with a wrapping difference of consecutive channel differences |
| Blosc2 ByteDelta | Zstd, Blosc clevel 8, 16-byte shuffle, per-byte delta and always-split |

The Rust recipes process channels in order and send the combined representation through one ordinary native Zstd level-16 frame. Each channel predictor starts from zero and carries across 128-record block boundaries. Bitpacking stores a width byte and little-endian bit fields. The optional patched form also stores a count, ordered one-byte positions and a varint for each outlier's high bits. The encoder chooses the smallest complete representation before the outer compressor. Short final blocks are encoded at their real length.

The reference uses the published Python-Blosc2 4.17.0 wheel and the same 256 KiB blocks, `typesize=16`, `SHUFFLE → BYTEDELTA`, and `ALWAYS_SPLIT` filter sequence as the earlier specialist minimum. It runs with one thread and no dictionary. Blosc clevel 8 maps to native Zstd 15 in the pinned upstream wrapper. Rust level 16 and Blosc's filter and split implementation have separate timing contexts. [Python-Blosc2 release](https://pypi.org/project/blosc2/4.17.0/) · [ByteDelta](https://blosc.org/posts/bytedelta-enhance-compression-toolset/) · [Pinned native level mapping](https://github.com/Blosc/c-blosc2/blob/365a4030f8b1aa684b5fd922d3b8c1feeef480f2/blosc/blosc2.c#L718-L740)

All six archives charge the same fixed 19-byte header, the original UTF-8 basename, the complete compressed stream and two 32-byte SHA-256 digests. The header records the signature/version, method, original and transformed lengths, and filename length. One digest covers restored content and the other covers the preceding archive bytes. The archive carries all data needed for decoding. The Rust frame decoder handles the Rust method tags. The Python comparator reads the Blosc2 tag and verifies the same envelope fields.

## Results

All 48 trials restored the original filename and exact bytes. The table shows total archive bytes and the medians of three timed runs per cell. Every repetition of a cell produced the same byte count.

| Recipe | Hamburg bytes | Hamburg encode / restore | Telemetry bytes | Telemetry encode / restore |
|---|---:|---:|---:|---:|
| Plain Zstd16 | 2,339,727 | 1,752 / 16.8 ms | 7,188,418 | 1,910 / 43.1 ms |
| Δ + varint | **1,036,433** | 492 / 11.8 ms | **1,708,376** | 986 / 22.4 ms |
| Δ + bitpack | 1,132,274 | 110 / 12.6 ms | 1,874,172 | 432 / 27.7 ms |
| Δ + patched bitpack | 1,088,798 | 101 / 12.2 ms | 1,840,323 | 434 / 24.5 ms |
| Δ² + patched bitpack | 1,194,907 | 135 / 12.7 ms | 1,943,576 | 180 / 23.2 ms |
| Blosc2 ByteDelta | 1,101,009 | 607 / 10.8 ms | 1,824,154 | 1,499 / 18.9 ms |

First difference and varints reduced archive size versus the matching plain Zstd16 by **55.7% on Hamburg** and **76.2% on telemetry**. They also produced **5.9% and 6.3%** smaller archives than the framed Blosc2 reference. On Hamburg that result was **7.1%** smaller than the earlier **1,115,774-byte** typed byte-delta archive from its separate format. The framed Blosc2 payload itself matched the earlier raw-chunk sizes. This pilot adds 112 bytes of framing to the Hamburg chunk and 98 bytes to telemetry. [Earlier Blosc2 trials](results/specialist-blosc2.csv)

Among the Rust recipes, first-difference patched packing supplied a faster Hamburg choice. It saved **43,476 bytes** over the same predictor with whole-block-width packing and encoded in **101 ms**. Varints saved another **52,365 bytes** with a **492 ms** median encode. Switching patched packing to a second difference increased the byte count on both inputs. These measurements apply to full-file restores with a known four-channel layout.

## Measurement and reproduction

The benchmark runs in memory on one logical Windows CPU. For each fixture and recipe it records one warmup and three measured repetitions. It randomizes the Rust recipe–fixture order each round and the two Blosc2 fixtures in a separate process stage. Timers include the encoder or decoder, transforms, framing, output allocation and both integrity digests. Fixture loading, initialization and the independent post-decode comparison are outside the timers. The comparison checks the full filename and every original byte on each restore. Other host workloads can share the OS and hardware. [Raw trials](results/integer-density.csv) · [Medians](results/integer-density-summary.csv) · [Host and settings](results/integer-density-host.json)

Build the standalone [Rust crate](integer-density/Cargo.toml) with its lockfile. Use Python 3.12 with `psutil` and `blosc2==4.17.0`. Set the two fixture paths to the files generated for the development and transfer screens.

```powershell
cargo build --locked --release --manifest-path research/zipwiz/combinations/integer-density/Cargo.toml
python research/zipwiz/combinations/integer_density.py `
  --bin "$integerDensityExe" `
  --dwd "$hamburgFixture" --numeric "$syntheticFixture" `
  --output "$results/integer-density" --core 2
```

The harness checks both input SHA-256 digests against the frozen fixtures and requires a fresh output prefix. The receipts distinguish native Zstd level 16 from Blosc clevel 8 and record the actual linked versions and binary hash.

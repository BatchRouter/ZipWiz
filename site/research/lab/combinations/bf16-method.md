# BF16 split-plane probe

Poppins appeared on arXiv on 9 December 2026 and was revised on 10 December. Section 2.2 describes the bit-level split used by DietGPU. A BF16 word has one sign bit, eight exponent bits and seven fraction bits. The exponent crosses the byte boundary. Build one byte from the exponent and another from the sign and fraction, then compress the streams independently. This probe uses only the CPU and the existing libzstd 1.6.0 backend. It measures the transform and its coding cost on two tensors. Poppins and DietGPU use GPU rANS and address weight-loading systems. [Poppins v2, section 2.2](https://arxiv.org/html/2612.15109v2#S2.SS2) · [DietGPU implementation](https://github.com/facebookresearch/dietgpu)

For little-endian bytes `lo` and `hi`, the exponent is `(hi << 1) | (lo >> 7)` and the residual is `(hi & 0x80) | (lo & 0x7f)`, with each result kept as one byte. The inverse uses `lo = (exponent << 7) | (residual & 0x7f)` and `hi = (residual & 0x80) | (exponent >> 1)`. Because both operations are integer bit rearrangements, they preserve all original bits. The exhaustive test covers all 65,536 words, including signed zeros and NaN payloads, and rejects a corrupted digest for every recipe.

## Data

The fixture script pins the Apache-2.0 Qwen2.5-0.5B revision `060db6499f32faf8b98477b0a26969ef7d8b9987`. It validates HTTP 206 status, exact Content-Range and CDN ETag for the length field, safetensors JSON, and both complete tensor ranges. It independently hashes the received header and tensor slices. The Hugging Face linked-object SHA-256 is `88c142557820ccad55bb59756bfcfcf891de9cc6202816bd346445188a0ed342`. The fixture script transfers only the requested slices, so the complete-object hash is upstream metadata. [Pinned model tree](https://huggingface.co/Qwen/Qwen2.5-0.5B/tree/060db6499f32faf8b98477b0a26969ef7d8b9987) · [Pinned license](https://huggingface.co/Qwen/Qwen2.5-0.5B/blob/060db6499f32faf8b98477b0a26969ef7d8b9987/LICENSE)

| Fixture | Shape | Bytes | Inclusive checkpoint range | SHA-256 |
|---|---:|---:|---|---|
| `model.layers.0.self_attn.o_proj.weight` | 896 × 896 | 1,605,632 | `298683680-300289311` | `8450c5e779c06840601c0b7420769b78cd2a06293cba8fe0ea172e40411dcdab` |
| `model.layers.0.mlp.gate_proj.weight` | 4864 × 896 | 8,716,288 | `281019680-289735967` | `6e6dd78db44916446c66f317f912975f5b9929d9b753fb58286318d50d662f22` |
| Deterministic uniform-bit control | 802,816 BF16 words | 1,605,632 | — | `1cf98f1ac5179bb2685f9e62e139ca30fb649caa2d429a1b9b53fc39da25a188` |

## Measurement

The 11 recipes are Store, plain Zstd at levels 1 and 3, ordinary two-byte shuffle followed by one Zstd stream at both levels, two separately adaptive ordinary byte planes at both levels, coded exponent with stored residual at both levels, and two separately adaptive exponent and residual planes at both levels. The two adaptive ordinary byte planes control for splitting the stream into sections while preserving the original byte boundaries. Adaptive planes use Zstd only when that plane strictly shrinks. Every recipe has the same 64-byte frame header and one BLAKE3 checksum of the original bytes. Frame sizes include the header and all codec overhead.

One warm round precedes seven recorded rounds. Each round visits every tensor and recipe in a seeded randomized order. The existing affinity wrapper pins the executable to one logical CPU and records the executable hash and system identity. Encode timing includes conversion, compression, checksum and frame assembly. Decode timing includes parsing, decompression, materializing the original bytes and checksum verification. The explicit equality check happens after each timing, including the warm round. Inputs are loaded into memory before timing, and Zstd contexts are reused across rounds. This is a CPU in-memory comparison of two complete tensors from the same model and layer. Storage, network transfer, full checkpoints, and cold starts require separate measurements.

Run from `research/zipwiz` in PowerShell, with a new directory in the temporary filesystem.

```powershell
$probeRoot = Join-Path $env:TEMP ('zipwiz-bf16-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $probeRoot | Out-Null
$probeFixtures = Join-Path $probeRoot 'fixtures'
$probeTarget = Join-Path $probeRoot 'target'
python combinations/bf16_fixture.py $probeFixtures
cargo build --manifest-path combinations/Cargo.toml --target-dir $probeTarget --locked --release --bin bf16-probe
cargo test --manifest-path combinations/Cargo.toml --target-dir $probeTarget --locked --release --bin bf16-probe
python combinations/pin.py --core 10 --meta "$probeRoot/run.json" "$probeTarget/release/bf16-probe.exe" "$probeFixtures/qwen-attention.bf16" "$probeFixtures/qwen-mlp.bf16" "$probeFixtures/uniform.bf16" > "$probeRoot/measurements.csv"
```

## Measured result

On 12 December 2026 on Windows x64, logical CPU 10, all 231 measured runs and 33 warm runs recovered the original bytes. The table shows frame bytes and the medians of seven rounds in milliseconds.

| Zstd level 1 recipe | Attention frame bytes | Encode / decode ms | MLP frame bytes | Encode / decode ms |
|---|---:|---:|---:|---:|
| Store | 1,605,696 | 0.660 / 0.661 | 8,716,352 | 3.369 / 3.256 |
| Plain | 1,261,276 | 2.222 / 2.299 | 6,822,354 | 12.229 / 12.619 |
| Byte shuffle, one stream | 1,112,379 | 4.406 / 1.654 | 5,994,431 | 24.570 / 9.470 |
| Two adaptive byte planes | 1,104,919 | 4.304 / 1.305 | 5,983,614 | 24.566 / 8.549 |
| Compressed exponent, stored residual | 1,100,310 | 4.033 / 1.339 | 5,945,875 | 21.162 / 8.815 |

The exponent transform produced 7,046,185 bytes across the two tensors, a 12.83% reduction from plain Zstd 1 and a 0.60% reduction from independent adaptive byte planes. Relative to plain Zstd 1, median encode took 1.73–1.82× as long and median decode took 0.58–0.70× as long. The small gain over ordinary byte planes matches their already skewed high byte. Empirical exponent entropy was 2.696 and 2.602 bits/byte for attention and MLP, compared with 2.771 and 2.730 for the original high bytes. Residual entropy was 7.958 and 7.956 bits/byte. These are byte-frequency estimates and omit positional dependence and format costs.

Adaptive exponent planes stored the residual for both real tensors and matched the size of the forced exponent-only recipe. On the uniform control, adaptive exponent planes stored both sections and matched the 1,605,696-byte Store frame, with median encode of 1.729 ms versus 0.640 ms for Store. The extra time favors an encoder bypass for unfamiliar data. These results support testing the transform as a typed BF16 specialization.

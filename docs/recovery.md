# Split volumes and recovery records

ZipWiz protects the exact bytes of an archive, including ZIP, TAR and native ZipWiz files. The archive format and encryption settings are independent of this operation. When a file has already lost bytes, recovery depends on the parity created from its earlier intact contents.

## Split and join

```text
zwz split bundle.zwz bundle.parts.json --part-size 64MiB --parity
zwz join bundle.parts.json restored.zwz
```

Split writes a JSON manifest and uniquely named data volumes beside it. With `--parity`, it adds one parity volume for each consecutive group of up to eight data volumes. Every group can reconstruct one missing, truncated or checksum-mismatched data volume using its verified parity volume. A shorter final part is zero-padded for the parity calculation and restored to its recorded length.

Keep the manifest and volumes together when moving or copying a set. The manifest contains the names, exact lengths, SHA-256 hashes, and the original archive's length and SHA-256. A separate checksum covers its canonical JSON payload. Join reads those names within the manifest directory and rejects unsafe, duplicate, or non-regular input paths.

Without `--parity`, joining requires every data volume. A healthy set can join without parity files. When a group needs to recover one bad volume, a missing or damaged parity volume makes that group unrecoverable. A damaged component stays as it was on disk. The command creates the recovered archive at the named new path.

## Protect and repair

```text
zwz protect bundle.zwz bundle.recovery --block-size 1MiB
zwz repair damaged.zwz bundle.recovery restored.zwz
```

Protect records SHA-256 for each sequential fixed-size block and for the complete original archive. It writes one XOR parity block per group of up to eight, plus a checksummed manifest, into the recovery record. With large archives and full groups, the parity occupies one eighth of the protected bytes. A short final group can have higher overhead.

Repair uses the original block offsets and lengths. It detects changed data and treats a truncated trailing block as an erasure. It can recover one damaged or absent block per group if that group's parity and remaining blocks verify. A file with inserted bytes can misalign many later blocks. Repair fails when a group exceeds its one-block capacity, a needed parity block fails verification, a source read fails, or the damaged file is longer than its protected length. Keep an accessible copy of the damaged archive and the original recovery record.

## Verification and limits

Both restore workflows verify the complete output length and SHA-256 before making it available at the requested path. When an input was [marked as downloaded](operations.md#downloaded-archives), the output is too. Output paths must be new. A temporary file beside the requested destination holds the result until it is verified. For splitting, ZipWiz stages the files, publishes each completed volume, then publishes the manifest as the commit point. If publication returns an error, ZipWiz rolls back the volumes it published for that attempt. Interrupted processes or power loss can leave staged files or volumes without a manifest.

Volume sizes range from one byte to 1 TiB and protection-block sizes from one byte to 64 MiB. A set or recovery record supports at most 65,536 data units, up to 1 PiB of original archive bytes subject to the selected unit size. Metadata is capped at 32 MiB. Zero-byte input is valid and produces metadata without data or parity units. Split, join and repair process data in 64 KiB strips and keep at most one group of source handles open. Protect also keeps one parity block in memory.

These checksums detect accidental damage. They are unkeyed, so a party that can rewrite the manifest can recompute them.

## Reproduce both recoveries

Run this PowerShell example with `zwz` on PATH. It creates a temporary archive, deletes one generated data volume and corrupts a separate copy of the source archive.

```powershell
$recoveryDemo = Join-Path ([System.IO.Path]::GetTempPath()) ("zipwiz-recovery-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $recoveryDemo | Out-Null
$payload = Join-Path $recoveryDemo "example.txt"
$original = Join-Path $recoveryDemo "example.zwz"
$manifest = Join-Path $recoveryDemo "example.parts.json"
$joined = Join-Path $recoveryDemo "joined.zwz"
$recovery = Join-Path $recoveryDemo "example.recovery"
$damaged = Join-Path $recoveryDemo "damaged.zwz"
$repaired = Join-Path $recoveryDemo "repaired.zwz"

[System.IO.File]::WriteAllText($payload, ("ZipWiz recovery example" * 1000))
zwz create $original $payload
if ($LASTEXITCODE) { throw "Create failed" }
zwz split $original $manifest --part-size 128 --parity
if ($LASTEXITCODE) { throw "Split failed" }
$firstPart = (Get-Content -Raw -LiteralPath $manifest | ConvertFrom-Json).manifest.parts[0].name
Remove-Item -LiteralPath (Join-Path $recoveryDemo $firstPart)
zwz join $manifest $joined
if ($LASTEXITCODE) { throw "Join failed" }

zwz protect $original $recovery --block-size 128
if ($LASTEXITCODE) { throw "Protect failed" }
Copy-Item -LiteralPath $original -Destination $damaged
$damageFile = [System.IO.File]::Open($damaged, [System.IO.FileMode]::Open)
try {
    $oldByte = $damageFile.ReadByte()
    $damageFile.Position = 0
    $damageFile.WriteByte($oldByte -bxor 255)
} finally {
    $damageFile.Dispose()
}
zwz repair $damaged $recovery $repaired
if ($LASTEXITCODE) { throw "Repair failed" }

$expected = (Get-FileHash -LiteralPath $original -Algorithm SHA256).Hash
foreach ($restored in $joined, $repaired) {
    if ((Get-FileHash -LiteralPath $restored -Algorithm SHA256).Hash -ne $expected) {
        throw "Archive SHA-256 mismatch"
    }
}
```

The automated library suite runs with `cargo test -p zipwiz-recovery`. Its deterministic fixtures cover both recovery paths, multiple groups, a shorter final unit, empty data, invalid metadata, corrupt parity, insufficient parity, and concurrent publication.


<p align="center"><img src="../.github/wiz-mark.svg" width="64" height="64" alt="ZipWiz"></p>

# ZipWiz reader fixtures

[ZipWiz README](../README.md) · [Test an archive with the CLI](../docs/cli.md#create-and-extract) · [ZWZ format](../docs/zwz-format.md)

Use the sample folder to try a create, test and restore round trip, or open a prebuilt archive to check reader compatibility.


The files under `sample/` are original release fixtures covered by the repository license. The `quick.zwz`, `standard.zwz` and `maximum.zwz` vectors contain the classic v1 file table. Readers must restore the same relative paths and file bytes on Windows, Linux and macOS.

`metadata.zwz` uses the v1 table with attributes. It adds `sample/empty-dir`, the zero-byte `sample/empty.txt` and `sample/second-hello.txt`. The second copy has the same bytes as `sample/hello.txt` and retains its own mode and modification time. The fixture checks modification times on all three platforms and Unix permissions on Linux and macOS.

| Path | Type | Unix mode | Modification time in UTC |
| --- | --- | --- | --- |
| `sample` | Directory | `0750` | `2024-01-01 00:00:00` |
| `sample/hello.txt` | File | `0755` | `2024-01-01 00:01:00.123456700` |
| `sample/nested` | Directory | `0711` | `2024-01-01 00:02:00` |
| `sample/nested/café.txt` | File | `0640` | `2024-01-01 00:03:00` |
| `sample/empty-dir` | Directory | `0751` | `2024-01-01 00:04:00` |
| `sample/empty.txt` | File | `0644` | `2024-01-01 00:05:00` |
| `sample/second-hello.txt` | File | `0600` | `2024-01-01 00:06:00` |

To regenerate the metadata vector, use a fresh copy of the `sample` directory with LF line endings on a Linux filesystem. Add the three entries, set the permissions and timestamps after creating the entire tree, then run `zwz create metadata.zwz sample --preset maximum` using this release's encoder.

All four SHA-256 digests appear in `SHA256SUMS`. Run `python scripts/check-reader.py --cli <path-to-zwz>` to check the vectors with a built CLI.

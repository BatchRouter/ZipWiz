# Public validation fixtures

Use these two cases to test the preset mechanisms from the development screen. The source selection and recipe were fixed independently of the benchmark outcomes.

| Case | Files | Input bytes | Path-order tree SHA-256 |
| --- | ---: | ---: | --- |
| `dwd-hamburg` | 1 | 8,414,208 | `baba2f90f29d4be6df53580d3d0c548e2bedc1e7337b685d881fb1a2c0878f16` |
| `zstd-releases` | 1,885 | 24,557,218 | `f50ac649c397becc5ea839d8d22ee31f072c97bd34567dd4cbeca0e6d05c22d4` |
| Total | 1,886 | 32,971,426 | `247aad05a112b9e256f2d3f6dec42427d467c2c167d553009964421366c3f798` |

## Zstandard source across releases

The case contains the original regular-file bytes and relative paths of three consecutive Zstandard release commits. The release tag is the first path segment. Each source tarball is pinned by download length, SHA-256 and embedded Git commit. The tree inventory excludes the two upstream command aliases `tests/cli-tests/bin/unzstd` and `tests/cli-tests/bin/zstdcat`, both symlinks to `zstd`. Upstream includes the BSD-3-Clause and GPLv2 license texts. [Upstream licensing](https://github.com/meta/zstd/blob/v1.5.7/README.md#license)

| Release | Commit | Regular files | Bytes |
| --- | --- | ---: | ---: |
| [v1.5.5](https://github.com/meta/zstd/releases/tag/v1.5.5) | `63779c798237346c2b245c546c40b72a5a5913fe` | 614 | 7,953,158 |
| [v1.5.6](https://github.com/meta/zstd/releases/tag/v1.5.6) | `794ea1b0afca0f020f4e57b6732332231fb23c70` | 634 | 8,249,254 |
| [v1.5.7](https://github.com/meta/zstd/releases/tag/v1.5.7) | `f8745da6ff1ad1e7bab384bd1f9d742439278e99` | 637 | 8,354,806 |

At matching paths, the first two releases share 482 identical files and have 129 changed files. The second and third releases share 474 identical files and have 156 changed files. In each adjacent pair, 34 changed files retain an identical last 4 KiB at a different offset.

## Deutscher Wetterdienst observations

The source is the [historical station 01975 Hamburg-Fuhlsbüttel download](https://opendata.dwd.de/climate_environment/CDC/observations_germany/climate/10_minutes/air_temperature/historical/10minutenwerte_TU_01975_20100101_20191231_hist.zip), published by Deutscher Wetterdienst (DWD), Climate Data Center, under CC BY 4.0. It covers 2010-01-01 00:00 through 2019-12-31 23:50 UTC. The pinned source contains one row every ten minutes throughout that period. [Dataset documentation](https://opendata.dwd.de/climate_environment/CDC/observations_germany/climate/10_minutes/air_temperature/DESCRIPTION_obsgermany_climate_10min_air_temperature_en.pdf) · [DWD CDC terms of use](https://opendata.dwd.de/climate_environment/CDC/Terms_of_use.pdf)

The single file `hamburg-01975-2010-2019.i32le` contains 525,888 records with a 16-byte stride. Each lane is a signed two's-complement 32-bit little-endian integer. The generator multiplies each selected decimal observation by ten exactly and encodes the published `-999` missing value as `-9990`. It keeps all rows in the source order, including rows with missing values. The binary file preserves the numeric values in the four selected columns. Timestamp, quality code, dew point, CSV syntax and metadata are outside this projection.

| Byte offset in record | DWD field | Measured quantity | Binary unit | Missing rows |
| ---: | --- | --- | --- | ---: |
| 0 | `PP_10` | Pressure at station height | 0.1 hPa | 138 |
| 4 | `TT_10` | Air temperature at 2 m | 0.1 °C | 126 |
| 8 | `TM5_10` | Air temperature at 5 cm | 0.1 °C | 135 |
| 12 | `RF_10` | Relative humidity at 2 m | 0.1 percentage point | 252 |

Use the same 8,414,208-byte binary file for every codec and transform comparison. An independent check unpacked all four lanes in all 525,888 rows and matched every result against the corresponding source decimal.

## Reproduce

Run [validation_fixtures.py](validation_fixtures.py) from the repository root with Python 3.10 or later.

```powershell
$validationRun = Join-Path ([System.IO.Path]::GetTempPath()) ("zipwiz-validation-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $validationRun | Out-Null
python -B research/zipwiz/combinations/validation_fixtures.py "$validationRun/data" --manifest "$validationRun/manifest.json"
```

The optional `--cache <directory>` reads available local copies named `zstd-v1.5.5.tar.gz`, `zstd-v1.5.6.tar.gz`, `zstd-v1.5.7.tar.gz` and `10minutenwerte_TU_01975_20100101_20191231_hist.zip`. Each must match its pin. The manifest is outside the data tree and records the sources, hashes, byte counts and measurement layout. The generator follows the [screen fixture digest and mtime conventions](fixtures.md#reproduce-the-input). The verified manifest SHA-256 is `3e474124123a20bd2a1d0187dda69b9448095160b8f4fe1a1de62b7d2fc1f7c3`.

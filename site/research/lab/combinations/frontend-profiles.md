# Linux archive frontends

The measured commands started the actual applications using their documented batch entry points. Ark, GNOME File Roller, and Engrampa wrote ZIP archives and extracted their own outputs. Xarchiver and The Unarchiver were measured as extractors. The Unarchiver rows use its official cross-platform `unar` CLI and apply to that build. Info-ZIP and the frozen ZipWiz Lab build ran in the same schedule as controls.

| Program | Measured scope | Entry points |
| --- | --- | --- |
| Ark | Create ZIP and extract it | `ark --add-to ARCHIVE ENTRY…` and `ark --batch --destination OUT ARCHIVE` |
| File Roller | Create ZIP and extract it | `file-roller --add-to=ARCHIVE ENTRY…` and `file-roller --extract-to=OUT ARCHIVE` |
| Engrampa | Create ZIP and extract it | `engrampa --add-to=ARCHIVE ENTRY…` and `engrampa --extract-to=OUT ARCHIVE` |
| Xarchiver | Extract the reference ZIP | `xarchiver --extract-to=OUT ARCHIVE`. The documented `--compress` option opens an archive-name dialog. |
| The Unarchiver | Extract reference ZIP and 7z | `unar -q -D -o OUT ARCHIVE` |
| Info-ZIP | Create and extract a level-6 ZIP | `zip -q -6 -r ARCHIVE ENTRY…` and `unzip -qq ARCHIVE -d OUT` |
| ZipWiz Lab | Create and extract the prototype's path-ordered solid Zstd-8 archive | `zipwiz-lab create path-solid-zstd8 TREE ARCHIVE` and `zipwiz-lab extract ARCHIVE OUT` |

The frontend ZIP results reflect each application's defaults and available libraries or helper commands. For the extractor tests, Info-ZIP created the fixed ZIP and 7-Zip created the fixed solid LZMA2 archive at level 5. Their creation and independent verification happened outside the measured extractor runs. Extractor-only rows contain source archive bytes and SHA-256, with no compression time or round-trip score. ZIP methods observed in the archives are in the raw rows. [Ark options](https://manpages.ubuntu.com/manpages/noble/man1/ark.1.html), [File Roller options](https://github.com/GNOME/file-roller/blob/master/README_COMMANDLINE), [Engrampa options](https://manpages.ubuntu.com/manpages/noble/man1/engrampa.1.html), [Xarchiver options](https://manpages.ubuntu.com/manpages/noble/man1/xarchiver.1.html), [The Unarchiver CLI](https://theunarchiver.com/command-line)

The lane used Docker Desktop under WSL2, an Ubuntu 24.04 image, an isolated virtual X display, and a private D-Bus session and home and XDG directories. The test container had no network and could run on logical CPU 2 only. The runner copied source files onto the container's local filesystem before timing and verified the three public trees against the checked-in manifests. All methods received a fresh restore directory on each run. Each restore was checked against relative path, byte length, and SHA-256 for every regular file. This scope covers file bytes and paths. Desktop interaction, visual responsiveness, empty-directory fidelity, and operating system metadata are outside the measured scope.

The runner used one warmup and two seeded, randomized measured rounds per profile and tree. Wall times include application start and filesystem writes, with a 60-second timeout per process. Xvfb and D-Bus were started before timing. The runner left the OS cache enabled between runs and measured ordinary write completion. The small sample supports descriptive medians for this container lane.

## Results

All 72 restores verified, including 48 measured trials and 24 warmups. Each cell gives archive bytes followed by median pack and restore milliseconds. For extraction-only rows, the pack field is blank.

| Profile | ripgrep | DWD Hamburg | Silesia Dickens |
| --- | ---: | ---: | ---: |
| Ark ZIP | 659,489 · 502 / 445 | 2,734,999 · 7,882 / 321 | 3,851,909 · 2,158 / 442 |
| File Roller ZIP | 642,666 · 10,862 / 10,996 | 2,576,663 · 10,546 / 11,051 | 3,682,005 · 10,449 / 10,974 |
| Engrampa ZIP | 642,666 · 1,690 / 455 | 2,576,663 · 3,422 / 359 | 3,682,005 · 5,604 / 375 |
| Xarchiver ZIP extraction | 677,165 · – / 473 | 2,865,536 · – / 393 | 3,868,916 · – / 497 |
| The Unarchiver ZIP extraction | 677,165 · – / 243 | 2,865,536 · – / 146 | 3,868,916 · – / 141 |
| The Unarchiver 7z extraction | 429,228 · – / 244 | 1,330,733 · – / 347 | 2,831,369 · – / 323 |
| Info-ZIP Deflate-6 | 677,165 · 115 / 151 | 2,865,536 · 1,097 / 118 | 3,868,916 · 773 / 116 |
| ZipWiz Lab, path-solid Zstd-8 | 482,228 · 117 / 118 | 2,654,447 · 527 / 94 | 3,308,790 · 854 / 97 |

File Roller's two measured operations each took roughly 10–11 seconds per call across these inputs in the private session. The run did not isolate the cause of that delay. Archive sizes for File Roller and Engrampa matched on all three fixtures.

## Reproduce

Use the pinned [development](fixtures.md) and [transfer](results/transfer-fixtures.json) fixtures. Copy the fixtures and runner with its `results/fixtures.json` and `results/transfer-fixtures.json` into a temporary Linux directory. Supply the executable built from the archived [Lab source revision](https://github.com/BatchRouter/CoreWiz/tree/0c55cec977cf1b00195dbff352820a07352926f3), using the binary SHA-256 recorded in the host receipt for an exact match.

The disposable image was built from Ubuntu 24.04 with the following packages. Check the image IDs and each installed version against the [host receipt](results/frontend-profiles-host.json).

```dockerfile
FROM ubuntu:24.04
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    ark file-roller engrampa xarchiver unar xvfb xauth x11-utils dbus-x11 xdg-utils \
    zip unzip 7zip p7zip-full zstd python3 fonts-dejavu-core ca-certificates \
    && apt-get clean && rm -rf /var/lib/apt/lists/*
```

In the example, `$stage` is the writable temporary directory mounted on `/stage`, `$image` is the disposable image, and its IDs come from `docker image inspect`. Choose an available logical CPU, passing the same value to the container and runner.

```sh
docker run --rm --init --cpuset-cpus=2 --network none --user 1000:1000 \
  --security-opt no-new-privileges --mount "type=bind,source=$stage,target=/stage" "$image" \
  xvfb-run -a dbus-run-session -- python3 -B /stage/harness/frontend_profiles.py \
    --fixture-root /stage/fixtures --validation-root /stage/validation \
    --lab /stage/zipwiz-lab --output-dir /stage/results \
    --image-id "$image_id" --base-image-id "$base_id"
```

[Runner](frontend_profiles.py) · [Raw trials](results/frontend-profiles.csv) · [Programs, image, and source archive receipts](results/frontend-profiles-host.json)

# ZipWiz command line

`zipwiz` runs without the desktop app. Use `zipwiz --help` for the command list and `zipwiz COMMAND --help` for a command's options. `zipwiz --version` prints the installed version.

## Create and extract

```sh
zipwiz create reports.zwz Reports
zipwiz create reports.zip Reports --format zip --preset maximum
zipwiz list reports.zwz
zipwiz find reports.zwz invoice
zipwiz extract reports.zwz restored --member Reports/2025
zipwiz test reports.zwz
```

`pack` is an alias for `create`. Pass the new archive path first, followed by one or more files or directories. Quote paths containing spaces. Use `--` before positional paths that begin with a dash.

The default preset is `standard`. Set `--preset quick` for a shorter creation time or `--preset maximum` for a denser archive. `--level` is a backend-specific override. `--format` sets the archive format explicitly when the filename extension is insufficient or you want to override it. Run `zipwiz formats` for the read, create, and password capabilities built into your copy.

`extract` takes a destination as its second positional argument or as `--output DIR`. With neither argument it creates a sibling folder named after the archive, such as `backups/reports` for `backups/reports.tar.zst`. An extensionless archive uses a sibling folder ending in `.extracted`. Extraction can add files to an existing directory and fails when it would overwrite an existing file.

Use `--member NAME` more than once to select several members for listing, finding, or extracting. Member names come from `zipwiz list` and use `/` between path components on every platform. A directory selection includes its descendants. `find` searches member names by case-insensitive substring.

## Change an archive

```sh
zipwiz add reports.zwz summary.txt
zipwiz update reports.zwz notes.txt --remove Reports/obsolete.txt
zipwiz replace-member reports.zwz Reports/index.txt new-index.txt
zipwiz rename reports.zwz Reports/index.txt Reports/contents.txt
zipwiz delete reports.zwz Reports/draft.txt
zipwiz delete reports.zwz --member Reports/scratch
```

`update` can add inputs and remove members in one operation. `replace-member` keeps the member's archive name and replaces its contents from the specified file. `rename` changes a member's archive path and fails if the destination conflicts with an existing member. Format capabilities and archive metadata determine which edits are supported.

## Passwords

Use `--password` or `-p` to open a terminal prompt with hidden input.

```sh
zipwiz create private.zwz Reports --password
zipwiz test private.zwz --password
zipwiz extract private.zwz restored --password
```

Use `--password-stdin` in automation and pipe a single UTF-8 line from your secret manager. The line ending is removed and other whitespace is kept. Both password options take no command-line value. `--password` requires a terminal and reports an error in a noninteractive process. An encrypted archive still requires its password after splitting, joining, or repair.

## Split and recover

```sh
zipwiz split reports.zwz reports.parts.json --part-size 64MiB --parity
zipwiz join reports.parts.json rejoined.zwz
zipwiz protect reports.zwz reports.recovery --block-size 1MiB
zipwiz repair damaged.zwz reports.recovery repaired.zwz
```

Keep the split manifest and its associated parts together. `combine` is an alias for `join`. Set `--part-size` and `--block-size` using bytes, decimal `KB`/`MB`/`GB`, or binary `KiB`/`MiB`/`GiB`. `protect` defaults to 1 MiB blocks. `repair` writes a new output file. See [Recovery and volumes](recovery.md) for what parity and protection can recover.

## Scripts and estimates

```sh
zipwiz formats --json
zipwiz list reports.zwz --json
zipwiz inspect reports.zwz --json
zipwiz estimate Reports --preset maximum --json
```

`list` and `find` return arrays of member records with `name`, `size`, and `is_dir`. `formats` returns an array of capability records. `inspect` reports the archive size and member totals. `estimate` reports estimated native ZipWiz payload bytes and codec time in milliseconds. It includes the number of bytes sampled and notes on how the trial relates to archive creation.

Commands that write, update, extract, or verify data return an action and path when called with `--json`. JSON is a single value on standard output. Diagnostics are on standard error. Exit code `0` means success, including `find` with an empty result. Exit code `1` means an operation failed and `2` means invalid command-line syntax.

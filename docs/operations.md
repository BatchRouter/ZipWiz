# Shared archive operations

The CLI and desktop use the same synchronous engine. Create uses an explicit format if supplied, then the filename suffix. A filename without a suffix defaults to ZipWiz. Open, list, extract and test choose a backend by archive contents. Capability details come from the installed engine.

Create verifies a complete staged archive before publishing it at a new name. Existing archive names require an explicit edit. Inputs are explicit files or directories, and a directory is stored under its own name. The engine rejects overlapping inputs, unsafe names, and output paths nested under a source directory. Links in the folders above an archive, input or destination are followed, and a destination that you name may itself be a link. Other links are rejected.

Extract accepts an empty selection for all members. A named directory includes its descendants. Extraction starts in a private directory. The engine checks the restored catalogue before publication and rejects links below the destination, directory/file overlaps, portable spelling collisions, and file overwrites. An existing output directory can receive new files and matching directories. Files keep their staged modified times and safe Unix modes. Newly created directories receive their own metadata after children, and existing directories keep their own modes and modified times. Publication is exclusive per file. If publication fails, the engine attempts to remove the files it published and directories it can remove while empty. Other applications can observe the individual publishes of a merge.

## Downloaded archives

Windows and macOS mark files that a browser or mail app saves. SmartScreen, Office Protected View and Gatekeeper check a file because of that mark. When an archive carries it, ZipWiz puts it on everything it writes from that archive:

- Extraction, including selected members and desktop working copies, marks every restored file. On macOS it also marks the folders it creates, because Gatekeeper checks the folder of an app. Files and folders that were already at the destination are not changed.
- An edit keeps the mark on the archive. Split, join, protect and repair mark their output.
- For a split archive, a mark on any part counts. This covers ZipWiz volume sets and the other volumes of a RAR set in the same folder.

On Windows, ZipWiz passes on zones 3 (internet) and 4 (restricted sites) from the `Zone.Identifier` stream. It writes only the zone. The download address and referrer stay out of the new files because they can contain private links. On macOS it copies the `com.apple.quarantine` attribute without the flag that records your approval of the archive, so programs from the archive still need their own approval. Modified times and permissions do not change.

A problem with the mark never stops an operation. FAT drives on Windows and some network shares cannot store it, and another program can keep ZipWiz from reading or writing it. ZipWiz then finishes the work, marks the files it can, and warns that the mark is missing or could not be checked. The CLI prints the warning on standard error and the desktop shows it in the status bar.

An archive cannot set these marks itself. Member names with `:` are refused, and stored extended attributes and alternate streams are not restored. Archives without a mark, and all archives on Linux, are handled as before.

## Editing and estimates

Update removes named members and adds input paths. Matching directories can be merged. `replace_member` changes the bytes of a single file while keeping its name and staged metadata. `rename_member` changes a file name or moves every descendant of a named directory, with collision checks before publication. Edits hold the original open for an exclusive update, save a private backup, and replace the original only after verifying the new archive. A successful edit removes the private backup.

Editing a protected archive requires its current password. Its members are unpacked in the system's temporary folder, which needs room for them. The supported native mode and approved uniform AES ZIP or 7z modes reuse that password and protection. Common ZIP, TAR and 7z archives can be edited in their original format when the backend can represent their metadata. Legacy and mixed encryption, unsupported foreign metadata, and formats without an editable profile remain read-only. Use create to choose a protection mode for a new archive.

Estimate runs the selected native encoder on at most 768 KiB of input bytes. Large inputs use 12 evenly spaced windows across path-ordered bytes. The result extrapolates payload and codec work from the measured samples. Its notes identify archive metadata, cryptography and filesystem work separately from the estimate. Long matches and duplicate content can change actual results.

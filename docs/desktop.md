# ZipWiz desktop

ZipWiz opens archives in a native desktop window on Windows, macOS and Linux. The toolbar puts Create, Open, Extract, Add and Test next to the file list. Manage contains Rename, Edit, Delete and Password. In a small window, More holds Settings, Manage, recent archives and the default app choice. The workspace strip switches between the archive browser and Volumes & recovery.

## Open, browse and verify

- Open an archive from the toolbar, a recent item, the command line, or a supported archive dropped into the window.
- Open folders with a double-click or Enter. Use the breadcrumbs to return to a folder. Search matches full member paths. Ctrl or Command-click adds and removes selection, and Shift-click selects a range. Selection survives filtering. The file view reports selected members outside the filter.
- Test runs the archive engine’s format-specific integrity check. Password opens a separate form for protected archives. Passwords are entered in a masked field and kept in the current window’s memory while they are needed.
- The toolbar’s Open, Create, Extract and Test actions support Ctrl or Command plus O, N, E and T. Delete opens a confirmation when the file list has a selection.

## Create and extract

Create accepts several files and folders. You can also drop source paths into the Create or Add dialog. Dropping source paths onto an editable archive offers a choice between adding them and creating a separate archive. A single dropped archive is detected by its content, with filename hints for common extensions. Standard is the default compression effort. Use the three-position slider or select Quick, Standard or Maximum beneath it. The estimate updates when you change the preset or source files. For the native .zwz format, estimated payload size and codec time come from a bounded sample. Archive framing, file I/O and encryption also affect the final output and wall time. Full archive creation time and size vary with data, format, storage and hardware.

Settings → Archive creation sets the format and compression preset that new archives start with. ZipWiz keeps only these two choices, never a password. A password for a new archive is entered twice. Choose a new output archive path. With a filter active, select members to extract them. Clear the filter to use Extract all. Choose a parent directory and review the new destination folder shown in the dialog. For a batch, each archive gets its own destination folder. A collision stops the batch before extraction begins. Files from a downloaded archive [stay marked as downloaded](operations.md#downloaded-archives) on Windows and macOS, so the system checks them before they open.

## Modify an archive

Add and Delete rewrite an archive through the shared engine. Delete asks for confirmation and shows the selected members and the target archive. Rename accepts an explicit new member path. Renaming a folder moves its subtree, and colliding paths are rejected. The browser enables edit actions only when the engine can safely rewrite the loaded archive. Edit a regular member by staging a working copy or choosing a replacement file. Reveal working copy opens its containing directory so you can choose an editor. Save back explicitly replaces the selected member. Close the other editor before saving back. An unsaved working copy is discarded when the edit dialog closes, which then takes its Cancel button. Reopen the archive if another process changes it while the working copy is open.

An archive operation runs in a background worker with a progress indicator and completion status. Cancel on a form dismisses it before the job starts. Cancel on the progress card stops the job and leaves your files as they were. After a save, it only skips reading the new file list, and after a batch extraction has begun, finished archives stay restored.

## Volumes and recovery

- Split writes a manifest and adjacent parts, with optional parity parts.
- Join verifies and reassembles a set into a new output archive.
- Make recovery data writes a sidecar for one archive.
- Repair reads the sidecar and writes a repaired copy to a new path when the data can be recovered.

## Shell entry points

These commands open the same desktop workflows that are available from the toolbar.

    zipwiz-desktop archive.zwz
    zipwiz-desktop --compress -- "folder A" "notes.txt"
    zipwiz-desktop --extract -- "one.zip" "two.zwz"
    zipwiz-desktop --version

Windows uses the same flags with `zipwiz-desktop.exe`. One bare archive argument opens the browser, and several open the Extract dialog. Compress and extract arguments populate the relevant dialog so you can review inputs and choose the destination before a write. Finder file-open integration is supplied by the macOS packaging bridge. File association and context actions are installed separately for each platform. `--version` works without a desktop session.


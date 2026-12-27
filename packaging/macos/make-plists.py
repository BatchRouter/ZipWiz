"""Write the ZipWiz app manifest and Finder Quick Action workflows."""

import plistlib
from pathlib import Path
import sys
import uuid

IDENTITY = "com.batchrouter.ZipWiz"
ARCHIVE = f"{IDENTITY}.archive"
# Keep in step with FOREIGN_TYPES in crates/desktop/src/defaults.rs.
IMPORTED_TYPES = [
    ("org.7-zip.7-zip-archive", "7-Zip archive", ["7z"]),
    ("com.rarlab.rar-archive", "RAR archive", ["rar"]),
    ("org.tukaani.xz-archive", "XZ archive", ["xz", "txz"]),
    ("org.facebook.zstandard-archive", "Zstandard archive", ["zst", "tzst"]),
]
FOREIGN_TYPES = [
    ("public.zip-archive", "ZIP archive", ["zip"]),
    ("public.tar-archive", "TAR archive", ["tar"]),
    ("org.gnu.gnu-zip-archive", "GZIP archive", ["gz"]),
    ("org.gnu.gnu-zip-tar-archive", "Gzipped TAR archive", ["tgz"]),
    ("public.bzip2-archive", "BZIP2 archive", ["bz2"]),
    *IMPORTED_TYPES,
]
APP = "com.apple.finder"
WORKFLOW_ACTION = "/System/Library/Automator/Run Shell Script.action"


def write(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("wb") as stream:
        plistlib.dump(data, stream)


def make_workflow(directory, mode, accepted):
    title = f"{mode.title()} with ZipWiz"
    identity = f"{IDENTITY}.{mode}"
    dest = directory / f"{title}.workflow" / "Contents"
    write(dest / "Info.plist", {
        "CFBundleName": title,
        "CFBundleIdentifier": identity,
        "NSServices": [{
            "NSMenuItem": {"default": title},
            "NSMessage": "runWorkflowAsService",
            "NSRequiredContext": {"NSApplicationIdentifier": APP},
            "NSSendFileTypes": accepted,
        }],
    })
    parameter_names = ("COMMAND_STRING", "inputMethod", "shell", "source")
    plist_types = {"Container": "List", "Types": ["com.apple.cocoa.path"]}
    action = {
        "AMAccepts": {**plist_types, "Optional": False},
        "AMActionVersion": "1.0",
        "AMApplication": ["Automator"],
        "AMParameterProperties": {key: {} for key in parameter_names},
        "AMProvides": plist_types,
        "ActionBundlePath": WORKFLOW_ACTION,
        "ActionName": "Run Shell Script",
        "ActionParameters": {
            "COMMAND_STRING": f'/usr/bin/open -n -b {IDENTITY} --args --{mode} -- "$@"',
            "CheckedForUserDefaultShell": True,
            "inputMethod": 1,
            "shell": "/bin/sh",
            "source": "",
        },
        "BundleIdentifier": "com.apple.RunShellScript",
        "CFBundleVersion": "1.0",
        "Class Name": "RunShellScriptAction",
        "UnlocalizedApplications": ["Automator"],
        "arguments": {},
        "isViewVisible": True,
        "nibPath": f"{WORKFLOW_ACTION}/Contents/Resources/Base.lproj/main.nib",
    }
    for key in ("UUID", "InputUUID", "OutputUUID"):
        action[key] = str(uuid.uuid5(uuid.NAMESPACE_URL, f"{identity}/{key}")).upper()
    write(dest / "document.wflow", {
        "AMApplicationBuild": "523",
        "AMApplicationVersion": "2.10",
        "AMDocumentVersion": "2",
        "actions": [{"action": action, "isViewVisible": True}],
        "connectors": {},
        "workflowMetaData": {
            "workflowTypeIdentifier": "com.apple.Automator.servicesMenu",
            "serviceInputTypeIdentifier": "com.apple.Automator.fileSystemObject",
            "serviceApplicationBundleID": APP,
        },
    })


def main():
    contents, version = Path(sys.argv[1]), sys.argv[2]
    write(contents / "Info.plist", {
        "CFBundleName": "ZipWiz",
        "CFBundleDisplayName": "ZipWiz",
        "CFBundleExecutable": "zipwiz-launcher",
        "CFBundleIconFile": "ZipWiz.icns",
        "CFBundleIdentifier": IDENTITY,
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "LSMinimumSystemVersion": "12.0",
        "LSApplicationCategoryType": "public.app-category.utilities",
        "NSHighResolutionCapable": True,
        "CFBundleDocumentTypes": [{
            "CFBundleTypeName": "ZipWiz archive",
            "CFBundleTypeRole": "Viewer",
            "LSHandlerRank": "Owner",
            "LSItemContentTypes": [ARCHIVE],
        }, {
            # Offer ZipWiz for the archives it reads. "Default" lets Finder use it when no
            # other app claims a type; Make ZipWiz the default in the app sets it explicitly.
            "CFBundleTypeName": "Archive",
            "CFBundleTypeRole": "Viewer",
            "LSHandlerRank": "Default",
            "LSItemContentTypes": [uti for uti, _, _ in FOREIGN_TYPES],
        }],
        "UTExportedTypeDeclarations": [{
            "UTTypeIdentifier": ARCHIVE,
            "UTTypeDescription": "ZipWiz archive",
            "UTTypeConformsTo": ["public.archive", "public.data"],
            "UTTypeTagSpecification": {
                "public.filename-extension": ["zwz"],
                "public.mime-type": ["application/x-zipwiz"],
            },
        }],
        # Types macOS does not define itself. Imported declarations yield to any system or
        # app definition of the same identifier.
        "UTImportedTypeDeclarations": [{
            "UTTypeIdentifier": uti,
            "UTTypeDescription": description,
            "UTTypeConformsTo": ["public.archive", "public.data"],
            "UTTypeTagSpecification": {"public.filename-extension": extensions},
        } for uti, description, extensions in IMPORTED_TYPES],
    })
    services = contents / "Resources/Finder Quick Actions"
    make_workflow(services, "compress", ["public.item"])
    make_workflow(services, "extract", [ARCHIVE, "public.archive", "public.iso-image"])


if __name__ == "__main__":
    main()

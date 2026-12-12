"""Write the ZipWiz app manifest and Finder Quick Action workflows."""

import plistlib
from pathlib import Path
import sys
import uuid

IDENTITY = "com.batchrouter.ZipWiz"
ARCHIVE = f"{IDENTITY}.archive"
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
    })
    services = contents / "Resources/Finder Quick Actions"
    make_workflow(services, "compress", ["public.item"])
    make_workflow(services, "extract", [ARCHIVE, "public.archive", "public.iso-image"])


if __name__ == "__main__":
    main()

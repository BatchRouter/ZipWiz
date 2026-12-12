"""Launch ZipWiz with the local files and folders selected in Nautilus."""
from pathlib import Path
import shutil
import subprocess

import gi

try:
    gi.require_version("Nautilus", "4.0")
except ValueError:
    gi.require_version("Nautilus", "3.0")
from gi.repository import Gio, GObject, Nautilus


ARCHIVES = (".zwz", ".zip", ".7z", ".rar", ".cab", ".iso", ".tar", ".tgz",
            ".tar.gz", ".tar.xz", ".tar.bz2", ".tar.zst")


class ZipWizMenu(GObject.GObject, Nautilus.MenuProvider):
    def get_file_items(self, *args):
        # Nautilus 3 passes a window before the selection.
        files = args[-1]
        paths = [Gio.File.new_for_uri(file.get_uri()).get_path() for file in files]
        executable = shutil.which("zipwiz-desktop")
        if executable is None:
            fallback = Path.home() / ".local/bin/zipwiz-desktop"
            executable = str(fallback) if fallback.is_file() else None
        if not executable or not paths or any(path is None for path in paths):
            return []
        compress = Nautilus.MenuItem(name="ZipWiz::Compress", label="Compress with ZipWiz")
        compress.connect("activate", self.launch, executable, "--compress", paths)
        if all(not item.is_directory() and path.lower().endswith(ARCHIVES)
               for item, path in zip(files, paths)):
            extract = Nautilus.MenuItem(name="ZipWiz::Extract", label="Extract with ZipWiz")
            extract.connect("activate", self.launch, executable, "--extract", paths)
            return [compress, extract]
        return [compress]

    @staticmethod
    def launch(_item, executable, action, paths):
        subprocess.Popen([executable, action, "--", *paths], stdin=subprocess.DEVNULL,
                         start_new_session=True)

//! Make ZipWiz the default app for the archive types it reads.
//!
//! Each system keeps this choice itself, so ZipWiz asks it in the system's own way:
//! Windows opens its Default apps page (Windows does not let apps set defaults directly),
//! macOS sets the handler through Launch Services, and Linux uses `xdg-mime`.

use anyhow::Result;

/// Desktop entry and macOS bundle identity, as installed by the packages.
#[cfg_attr(windows, allow(dead_code))]
const APP_ID: &str = "com.batchrouter.ZipWiz";

/// MIME types in `com.batchrouter.ZipWiz.desktop`. Keep in step with that file and install.sh.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
const MIME_TYPES: &[&str] = &[
    "application/x-zipwiz",
    "application/zip",
    "application/x-7z-compressed",
    "application/vnd.rar",
    "application/x-rar",
    "application/x-rar-compressed",
    "application/x-tar",
    "application/x-compressed-tar",
    "application/gzip",
    "application/x-gzip",
    "application/x-bzip2",
    "application/x-bzip-compressed-tar",
    "application/x-xz",
    "application/x-xz-compressed-tar",
    "application/zstd",
    "application/x-zstd-compressed-tar",
];

/// Uniform type identifiers in the app's Info.plist. Keep in step with make-plists.py.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const TYPE_IDENTIFIERS: &[&str] = &[
    "com.batchrouter.ZipWiz.archive",
    "public.zip-archive",
    "public.tar-archive",
    "org.gnu.gnu-zip-archive",
    "org.gnu.gnu-zip-tar-archive",
    "public.bzip2-archive",
    "org.7-zip.7-zip-archive",
    "com.rarlab.rar-archive",
    "org.tukaani.xz-archive",
    "org.facebook.zstandard-archive",
];

/// Ask the system to open archives with ZipWiz. Returns a sentence for the status bar.
pub(crate) fn make_default() -> Result<String> {
    platform::make_default()
}

/// A program below the Windows folder, named in full. For a bare name, Windows first looks in
/// the folder ZipWiz was opened from, which for a portable copy can be a Downloads folder.
#[cfg(any(windows, test))]
pub(crate) fn windows_program(path: &str) -> std::process::Command {
    let windows = std::env::var_os("SystemRoot")
        .map_or_else(|| r"C:\Windows".into(), std::path::PathBuf::from);
    std::process::Command::new(windows.join(path))
}

#[cfg(windows)]
mod platform {
    use super::windows_program;
    use anyhow::{Context, Result, bail};

    pub(super) fn make_default() -> Result<String> {
        // The installer registers ZipWiz under this key; a portable copy is not registered.
        let registered = windows_program(r"System32\reg.exe")
            .args([
                "query",
                r"HKCU\Software\RegisteredApplications",
                "/v",
                "ZipWiz",
            ])
            .output()
            .is_ok_and(|output| output.status.success());
        if !registered {
            bail!(
                "Install ZipWiz with the Windows installer to register its archive types, then try again."
            );
        }
        windows_program("explorer.exe")
            .arg("ms-settings:defaultapps?registeredAppUser=ZipWiz")
            .spawn()
            .context("Could not open Windows Default apps")?;
        Ok("Windows Default apps is open. Choose Set default to open every archive type with ZipWiz.".into())
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::{APP_ID, TYPE_IDENTIFIERS};
    use anyhow::{Result, bail};
    use std::ffi::c_void;

    type CFStringRef = *const c_void;
    const UTF8: u32 = 0x0800_0100; // kCFStringEncodingUTF8
    const ALL_ROLES: u32 = 0xFFFF_FFFF; // kLSRolesAll

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithBytes(
            allocator: *const c_void,
            bytes: *const u8,
            length: isize,
            encoding: u32,
            external: u8,
        ) -> CFStringRef;
        fn CFRelease(value: *const c_void);
    }

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        fn LSSetDefaultRoleHandlerForContentType(
            content_type: CFStringRef,
            role: u32,
            handler: CFStringRef,
        ) -> i32;
    }

    /// An owned Core Foundation string, released on drop.
    struct CfString(CFStringRef);

    impl CfString {
        fn new(text: &str) -> Option<Self> {
            // SAFETY: the bytes are valid UTF-8 for the call; a null result is checked.
            let value = unsafe {
                CFStringCreateWithBytes(
                    std::ptr::null(),
                    text.as_ptr(),
                    text.len() as isize,
                    UTF8,
                    0,
                )
            };
            (!value.is_null()).then_some(Self(value))
        }
    }

    impl Drop for CfString {
        fn drop(&mut self) {
            // SAFETY: the string was created above and is released once.
            unsafe { CFRelease(self.0) }
        }
    }

    pub(super) fn make_default() -> Result<String> {
        let Some(handler) = CfString::new(APP_ID) else {
            bail!("Could not prepare the ZipWiz bundle identifier.");
        };
        let mut failed = Vec::new();
        for identifier in TYPE_IDENTIFIERS {
            let status = match CfString::new(identifier) {
                // SAFETY: both strings are valid for the duration of the call.
                Some(kind) => unsafe {
                    LSSetDefaultRoleHandlerForContentType(kind.0, ALL_ROLES, handler.0)
                },
                None => -1,
            };
            if status != 0 {
                failed.push(*identifier);
            }
        }
        if failed.len() == TYPE_IDENTIFIERS.len() {
            bail!(
                "macOS did not accept ZipWiz as the default. Move ZipWiz to Applications and try again."
            );
        }
        Ok(if failed.is_empty() {
            "ZipWiz now opens archives by default.".into()
        } else {
            format!(
                "ZipWiz now opens most archives by default. macOS kept another app for {}.",
                failed.join(", ")
            )
        })
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    use super::{APP_ID, MIME_TYPES};
    use anyhow::{Context, Result, ensure};
    use std::{
        env,
        ffi::OsString,
        path::{Path, PathBuf},
        process::Command,
    };

    pub(super) fn make_default() -> Result<String> {
        let desktop = format!("{APP_ID}.desktop");
        // xdg-mime accepts a missing entry, which would leave archives without an app.
        // An AppImage or portable copy does not install one.
        ensure!(
            entry_installed(
                &desktop,
                env::var_os("XDG_DATA_HOME"),
                env::var_os("HOME"),
                env::var_os("XDG_DATA_DIRS"),
            ),
            "Install ZipWiz with a Linux package or install.sh to register its archive types, then try again."
        );
        let status = Command::new("xdg-mime")
            .arg("default")
            .arg(&desktop)
            .args(MIME_TYPES)
            .status()
            .context("Could not run xdg-mime. Install xdg-utils, then try again")?;
        ensure!(
            status.success(),
            "xdg-mime could not set ZipWiz as the default."
        );
        Ok("ZipWiz now opens archives by default.".into())
    }

    /// Look for a desktop entry in the XDG data directories, with the specification's defaults.
    fn entry_installed(
        desktop: &str,
        data_home: Option<OsString>,
        home: Option<OsString>,
        data_dirs: Option<OsString>,
    ) -> bool {
        let user = data_home
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| home.map(|home| Path::new(&home).join(".local/share")));
        let system = data_dirs
            .filter(|dirs| !dirs.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        user.into_iter()
            .chain(env::split_paths(&system))
            .any(|data| data.join("applications").join(desktop).is_file())
    }

    #[test]
    fn finds_only_installed_desktop_entries() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let none = Some(root.join("none").into_os_string());
        let found = |data_home, home, dirs| entry_installed("app.desktop", data_home, home, dirs);
        assert!(!found(none.clone(), None, none.clone()));

        let applications = root.join(".local/share/applications");
        std::fs::create_dir_all(&applications).unwrap();
        std::fs::write(applications.join("app.desktop"), "").unwrap();
        let data = Some(root.join(".local/share").into_os_string());
        let home = Some(root.as_os_str().to_owned());
        assert!(found(data.clone(), None, none.clone()));
        assert!(found(None, home.clone(), none.clone()));
        assert!(found(Some("relative".into()), home, none.clone()));
        assert!(found(none, None, data));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_programs_are_named_in_full() {
        for name in ["explorer.exe", r"System32\reg.exe"] {
            let command = windows_program(name);
            let program = std::path::Path::new(command.get_program());
            assert!(program.ends_with(name) && program != std::path::Path::new(name));
            #[cfg(windows)]
            assert!(program.is_absolute() && program.is_file(), "{program:?}");
        }
    }

    /// The lists must match the packaged desktop entry and plist generator, or the system
    /// would be asked to use ZipWiz for types the packages never declared.
    #[test]
    fn type_lists_match_the_packages() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        let desktop = std::fs::read_to_string(format!(
            "{root}/integrations/linux/share/applications/com.batchrouter.ZipWiz.desktop"
        ))
        .unwrap();
        let declared = desktop
            .lines()
            .find_map(|line| line.strip_prefix("MimeType="))
            .unwrap();
        for mime in MIME_TYPES {
            assert!(declared.split(';').any(|item| item == *mime), "{mime}");
        }
        let plists =
            std::fs::read_to_string(format!("{root}/packaging/macos/make-plists.py")).unwrap();
        for identifier in TYPE_IDENTIFIERS.iter().skip(1) {
            assert!(
                plists.contains(&format!("\"{identifier}\"")),
                "{identifier}"
            );
        }
        let installer = std::fs::read_to_string(format!("{root}/install.sh")).unwrap();
        for mime in MIME_TYPES {
            assert!(installer.contains(mime), "{mime}");
        }
    }
}

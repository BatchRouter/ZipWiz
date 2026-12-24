#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod browse;
mod defaults;
mod forms;
mod icons;
mod jobs;
mod settings;

use eframe::egui;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "Usage: zipwiz-desktop [ARCHIVE...] | --compress [--] PATH... | --extract [--] ARCHIVE... | --version";
const APP_ID: &str = "com.batchrouter.ZipWiz";

#[derive(Debug, PartialEq, Eq)]
enum Launch {
    Empty,
    Open(PathBuf),
    Compress(Vec<PathBuf>),
    Extract(Vec<PathBuf>),
    Version,
    Help,
}

fn launch_arguments(arguments: impl IntoIterator<Item = OsString>) -> Result<Launch, &'static str> {
    let mut args = arguments.into_iter();
    let Some(first) = args.next() else {
        return Ok(Launch::Empty);
    };
    if first == "--version" || first == "--help" || first == "-h" {
        if args.next().is_some() {
            return Err(USAGE);
        }
        return Ok(if first == "--version" {
            Launch::Version
        } else {
            Launch::Help
        });
    }
    if first == "--compress" || first == "--extract" {
        let mut args = args.peekable();
        if args.peek().is_some_and(|arg| arg == "--") {
            args.next();
        }
        let paths: Vec<PathBuf> = args.map(PathBuf::from).collect();
        if paths.is_empty() || paths.iter().any(|path| path.as_os_str().is_empty()) {
            return Err(USAGE);
        }
        return Ok(if first == "--compress" {
            Launch::Compress(paths)
        } else {
            Launch::Extract(paths)
        });
    }
    let file = if first == "--" {
        args.next().ok_or(USAGE)?
    } else {
        first
    };
    // File managers pass every selected archive at once.
    let mut paths: Vec<PathBuf> = std::iter::once(file)
        .chain(args)
        .map(PathBuf::from)
        .collect();
    if paths.iter().any(|path| path.as_os_str().is_empty()) {
        return Err(USAGE);
    }
    Ok(if paths.len() == 1 {
        Launch::Open(paths.remove(0))
    } else {
        Launch::Extract(paths)
    })
}

fn main() -> ExitCode {
    let launch = match launch_arguments(std::env::args_os().skip(1)) {
        Ok(value) => value,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    match launch {
        Launch::Version => {
            println!("zipwiz-desktop {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Launch::Help => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let viewport = wiz_ui::frameless(egui::ViewportBuilder::default())
        .with_app_id(APP_ID)
        .with_title("ZipWiz")
        .with_active(std::env::var_os("EFRAME_SCREENSHOT_TO").is_none())
        .with_inner_size([1130.0, 710.0])
        .with_min_inner_size([490.0, 430.0]);
    let viewport = match eframe::icon_data::from_png_bytes(include_bytes!(
        "../../../site/assets/zipwiz.png"
    )) {
        Ok(icon) => viewport.with_icon(icon),
        Err(_) => viewport,
    };
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    match eframe::run_native(
        "ZipWiz",
        options,
        Box::new(move |creation| Ok(Box::new(app::Desktop::new(&creation.egui_ctx, launch)))),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ZipWiz could not open a window. {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Launch, &'static str> {
        launch_arguments(args.iter().map(OsString::from))
    }

    #[test]
    fn shell_arguments_preserve_all_paths() {
        assert_eq!(
            parse(&["--compress", "--", "Å file", "-named"]),
            Ok(Launch::Compress(vec!["Å file".into(), "-named".into()]))
        );
        assert_eq!(
            parse(&["--extract", "first.zip", "second.zwz"]),
            Ok(Launch::Extract(vec![
                "first.zip".into(),
                "second.zwz".into()
            ]))
        );
        assert_eq!(
            parse(&["--", "-archive.zwz"]),
            Ok(Launch::Open("-archive.zwz".into()))
        );
        assert!(parse(&["--extract"]).is_err());
        assert_eq!(
            parse(&["one.zip", "two.zip"]),
            Ok(Launch::Extract(vec!["one.zip".into(), "two.zip".into()]))
        );
        assert!(parse(&["one.zip", ""]).is_err());
    }
}

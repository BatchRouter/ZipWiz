//! A cancel must stop a vendor restore of one large member, which goes straight into its file
//! outside Windows. This is its own test binary because the progress session is process-wide.

use anyhow::{Result, ensure};
use std::{env, fs, path::PathBuf, process::Command};
use zipwiz_formats::{capabilities, extract};
use zipwiz_model::{Options, progress};

#[test]
fn cancel_stops_a_direct_member_restore() -> Result<()> {
    let Some(executable) = env::var_os("ZIPWIZ_7Z").map(PathBuf::from) else {
        return Ok(());
    };
    let scratch = tempfile::tempdir()?;
    let tree = scratch.path().join("tree");
    fs::create_dir_all(&tree)?;
    let big: Vec<u8> = (0..6_000_000u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    fs::write(tree.join("big.bin"), &big)?;
    let archive = scratch.path().join("tree.wim");
    let result = Command::new(&executable)
        .args(["a", "-twim", "-r", "--"])
        .arg(&archive)
        .arg("*")
        .current_dir(&tree)
        .output()?;
    ensure!(result.status.success(), "7-Zip could not create WIM");
    if !capabilities().iter().any(|c| c.format == "wim" && c.read) {
        return Ok(());
    }

    let state = progress::Progress::new();
    let _session = progress::watch(state.clone());
    state.cancel();
    let out = tempfile::tempdir()?;
    let error = extract(&archive, out.path(), &[], &Options::default())
        .expect_err("a cancelled restore must fail");
    assert!(progress::is_cancellation(&error), "{error:#}");
    Ok(())
}

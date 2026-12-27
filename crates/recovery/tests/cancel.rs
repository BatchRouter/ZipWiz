// Progress is shared by the whole process, so cancelling gets a test program of its own.
use std::fs;
use zipwiz_model::progress::{self, Progress};
use zipwiz_recovery::{join, protect, repair, split};

#[test]
fn a_cancelled_job_publishes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let path = |name: &str| folder.path().join(name);
    fs::write(path("archive"), vec![7u8; 4096]).unwrap();
    split(&path("archive"), &path("set.zwv"), 1024, true).unwrap();
    protect(&path("archive"), &path("record.zwr"), 1024).unwrap();
    let count = || fs::read_dir(folder.path()).unwrap().count();
    let before = count();

    let cancelled = Progress::new();
    cancelled.cancel();
    let _session = progress::watch(cancelled);
    for result in [
        split(&path("archive"), &path("other.zwv"), 1024, true),
        join(&path("set.zwv"), &path("joined")),
        protect(&path("archive"), &path("other.zwr"), 1024),
        repair(&path("archive"), &path("record.zwr"), &path("repaired")),
    ] {
        assert!(progress::is_cancellation(&result.unwrap_err()));
    }
    assert_eq!(count(), before);
}

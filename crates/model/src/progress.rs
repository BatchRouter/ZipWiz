//! Byte progress and cancellation for one long-running archive operation.
//!
//! A front end creates a [`Progress`], calls [`watch`] on the thread that runs the operation and
//! reads [`Progress::snapshot`] while it works. The engine reports phases with [`phase`] and counts
//! bytes through [`Reader`], [`Writer`] or [`advance`]. Without a watched operation, as in the
//! command-line tool, every call is a no-op.

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// Shared state for one operation.
#[derive(Default)]
pub struct Progress {
    done: AtomicU64,
    total: AtomicU64,
    cancelled: AtomicBool,
    phase: Mutex<&'static str>,
}

/// A consistent view of a [`Progress`] for display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub phase: &'static str,
    pub done: u64,
    /// Zero when the size of the current phase is not known yet.
    pub total: u64,
}

impl Snapshot {
    /// Completed fraction of the current phase, when its size is known.
    pub fn fraction(self) -> Option<f32> {
        (self.total > 0).then(|| (self.done.min(self.total) as f64 / self.total as f64) as f32)
    }
}

impl Progress {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            phase: *self.phase.lock().unwrap_or_else(PoisonError::into_inner),
            done: self.done.load(Ordering::Relaxed),
            total: self.total.load(Ordering::Relaxed),
        }
    }

    /// Ask the operation to stop at its next progress point.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

/// Message carried by the error returned after [`Progress::cancel`].
pub const CANCELLED: &str = "cancelled by user";

/// True when an error chain was caused by a cancellation.
pub fn is_cancellation(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| cause.to_string() == CANCELLED)
}

static ACTIVE: Mutex<Option<Arc<Progress>>> = Mutex::new(None);

fn active() -> Option<Arc<Progress>> {
    ACTIVE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Report to `progress` until the returned guard is dropped.
#[must_use = "progress is reported only while the guard is alive"]
pub fn watch(progress: Arc<Progress>) -> Session {
    *ACTIVE.lock().unwrap_or_else(PoisonError::into_inner) = Some(progress);
    Session(())
}

/// Stops reporting when dropped.
pub struct Session(());

impl Drop for Session {
    fn drop(&mut self) {
        *ACTIVE.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// Start a named phase. `total` is the byte count of the phase, or zero when unknown.
pub fn phase(name: &'static str, total: u64) {
    if let Some(progress) = active() {
        *progress
            .phase
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = name;
        progress.total.store(total, Ordering::Relaxed);
        progress.done.store(0, Ordering::Relaxed);
    }
}

/// Add bytes that were discovered after the phase started.
pub fn add_total(bytes: u64) {
    if let Some(progress) = active() {
        progress.total.fetch_add(bytes, Ordering::Relaxed);
    }
}

/// Count finished bytes. Returns an error once the operation was cancelled.
pub fn advance(bytes: u64) -> io::Result<()> {
    if let Some(progress) = active() {
        progress.done.fetch_add(bytes, Ordering::Relaxed);
        if progress.is_cancelled() {
            return Err(io::Error::other(CANCELLED));
        }
    }
    Ok(())
}

/// Report an absolute position, for tools that print their own percentage.
pub fn set_done(done: u64) -> io::Result<()> {
    if let Some(progress) = active() {
        progress.done.store(done, Ordering::Relaxed);
        if progress.is_cancelled() {
            return Err(io::Error::other(CANCELLED));
        }
    }
    Ok(())
}

/// Check for cancellation without counting bytes.
pub fn checkpoint() -> io::Result<()> {
    advance(0)
}

/// Counts bytes read from the inner reader.
pub struct Reader<R>(pub R);

impl<R: Read> Read for Reader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.0.read(buf)?;
        advance(read as u64)?;
        Ok(read)
    }
}

/// Counts bytes written to the inner writer.
pub struct Writer<W>(pub W);

impl<W: Write> Write for Writer<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.0.write(buf)?;
        advance(written as u64)?;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_phases_and_stops_after_cancel() {
        let progress = Progress::new();
        {
            let _session = watch(progress.clone());
            phase("Reading", 10);
            io::copy(&mut Reader(&b"12345"[..]), &mut io::sink()).unwrap();
            assert_eq!(
                progress.snapshot(),
                Snapshot {
                    phase: "Reading",
                    done: 5,
                    total: 10
                }
            );
            assert_eq!(progress.snapshot().fraction(), Some(0.5));
            progress.cancel();
            let error = io::copy(&mut Reader(&b"6"[..]), &mut io::sink()).unwrap_err();
            assert!(is_cancellation(&anyhow::Error::new(error)));
        }
        // After the session ends, counting is a no-op.
        assert!(advance(7).is_ok());
        assert_eq!(progress.snapshot().done, 6);
    }
}

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::Instant;
use zipwiz_model::{Options, Source};

use crate::{native_format, paths::collect_inputs};

const MAX_SAMPLES: u64 = 12;
const WINDOW_BYTES: u64 = 64 * 1024;
const BUDGET: u64 = MAX_SAMPLES * WINDOW_BYTES;

#[derive(Clone, Debug, Serialize)]
pub struct Estimate {
    pub input_bytes: u64,
    pub estimated_bytes: u64,
    pub estimated_ms: u64,
    pub sample_bytes: u64,
    pub sample_encoded_bytes: u64,
    pub sample_count: usize,
    pub sampled_files: usize,
    pub notes: Vec<String>,
}

/// Estimate native payload size and codec time from a bounded local trial.
pub fn estimate(inputs: &[PathBuf], options: &Options) -> Result<Estimate> {
    ensure!(!inputs.is_empty(), "provide at least one input path");
    ensure!(
        options.format.as_deref().is_none_or(native_format),
        "estimation is available for the native ZipWiz format only"
    );

    let sources = collect_inputs(inputs)?;
    let files: Vec<_> = sources
        .iter()
        .filter(|entry| !entry.is_dir && entry.size > 0)
        .collect();
    let mut ends = Vec::with_capacity(files.len());
    let mut total = 0u64;
    for file in &files {
        total = total
            .checked_add(file.size)
            .context("input byte count exceeds the supported range")?;
        ends.push(total);
    }
    let mut notes = vec![
        "Estimated bytes cover encoded payload. Filenames, archive framing, checksums and optional encryption are additional.".into(),
        "Estimated time extrapolates the measured codec work of this trial. It excludes disk I/O, archive bookkeeping and encryption.".into(),
        "Archive layout, larger compression windows and duplicate data can change the result.".into(),
    ];
    if total == 0 {
        notes.push("The selection contains no file data to sample.".into());
        return Ok(Estimate {
            input_bytes: 0,
            estimated_bytes: 0,
            estimated_ms: 0,
            sample_bytes: 0,
            sample_encoded_bytes: 0,
            sample_count: 0,
            sampled_files: 0,
            notes,
        });
    }

    let numeric_candidate = files.len() == 1 && total.is_multiple_of(16);
    let windows = sample_windows(total, numeric_candidate);
    let mut visited = vec![false; files.len()];
    let mut sample_bytes = 0;
    let mut encoded_bytes = 0u64;
    let mut codec_ns = 0u128;
    for (offset, length) in &windows {
        let bytes = read_window(&files, &ends, &mut visited, *offset, *length)?;
        let started = Instant::now();
        let encoded = if numeric_candidate {
            zipwiz_native::sample_size(&bytes, options)?
        } else {
            zipwiz_native::sample_size_unfiltered(&bytes, options)?
        };
        codec_ns += started.elapsed().as_nanos();
        encoded_bytes = encoded_bytes
            .checked_add(encoded)
            .context("sample byte count exceeds the supported range")?;
        sample_bytes += length;
    }
    notes.push(if total <= BUDGET {
        "The trial encoded all input bytes as one continuous sample.".into()
    } else {
        "The trial sampled evenly spaced windows across path-ordered input bytes. Unsampled regions may differ.".into()
    });

    let estimated_bytes =
        (u128::from(encoded_bytes) * u128::from(total)).div_ceil(u128::from(sample_bytes));
    let estimated_ms = codec_ns
        .saturating_mul(u128::from(total))
        .div_ceil(u128::from(sample_bytes) * 1_000_000);
    Ok(Estimate {
        input_bytes: total,
        estimated_bytes: u64::try_from(estimated_bytes).unwrap_or(u64::MAX),
        estimated_ms: u64::try_from(estimated_ms).unwrap_or(u64::MAX),
        sample_bytes,
        sample_encoded_bytes: encoded_bytes,
        sample_count: windows.len(),
        sampled_files: visited.iter().filter(|&&sampled| sampled).count(),
        notes,
    })
}

fn sample_windows(total: u64, align_records: bool) -> Vec<(u64, u64)> {
    if total <= BUDGET {
        return vec![(0, total)];
    }
    (0..MAX_SAMPLES)
        .map(|index| {
            let span = total / MAX_SAMPLES;
            let start = span * index;
            let offset = start + (span - WINDOW_BYTES) / 2;
            let offset = if align_records {
                offset / 16 * 16
            } else {
                offset
            };
            (offset, WINDOW_BYTES)
        })
        .collect()
}

fn read_window(
    files: &[&Source],
    ends: &[u64],
    visited: &mut [bool],
    start: u64,
    length: u64,
) -> Result<Vec<u8>> {
    let mut index = ends.partition_point(|&end| end <= start);
    let mut offset = start;
    let mut bytes = vec![0; usize::try_from(length)?];
    let mut rest = bytes.as_mut_slice();
    while !rest.is_empty() {
        let file = files[index];
        let file_start = ends[index] - file.size;
        let chunk = usize::try_from((ends[index] - offset).min(rest.len() as u64))?;
        let (part, remaining) = rest.split_at_mut(chunk);
        let mut reader = File::open(&file.path)?;
        reader.seek(SeekFrom::Start(offset - file_start))?;
        reader
            .read_exact(part)
            .with_context(|| format!("sampling {}", file.path.display()))?;
        visited[index] = true;
        rest = remaining;
        offset += chunk as u64;
        index += 1;
    }
    Ok(bytes)
}

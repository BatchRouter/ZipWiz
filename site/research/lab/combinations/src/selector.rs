//! A bounded experiment in encoder-only selection. Every selected encoding
//! can already be read by the ordinary decoder. No names or extensions are inspected.

use super::{Config, Entry, configs, encode};
use std::collections::HashSet;

const BASE: &str = "path-256k-zstd3";
const STORE: &str = "path-solid-store";
const DEDUP: &str = "path-cdc64k-zstd3-raw-dedup";
const NUMERIC: &str = "path-256k-zstd3-delta4-lag16-shuffle4";
const RECORDS: &str = "file-zstd3-sao-shuffle28-header28";

fn sampled_duplicates(files: &[Entry], total: usize) -> bool {
    let mut keys = HashSet::new();
    let mut duplicates = 0;
    let mut examined = 0;
    let mut examined_bytes = 0;
    for file in files.iter().filter(|e| e.data.len() >= 32 * 1024).take(64) {
        let len = file.data.len();
        let mut key = blake3::Hasher::new();
        key.update(&(len as u64).to_le_bytes());
        for fifth in [1, 2, 4] {
            let offset = (len - 512) / 5 * fifth;
            key.update(&file.data[offset..offset + 512]);
        }
        duplicates += usize::from(!keys.insert(key.finalize()));
        examined += 1;
        examined_bytes += len;
    }
    examined >= 3 && duplicates * 5 >= examined && examined_bytes >= total / 2
}

fn samples(files: &[Entry], total: usize) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut file_id = 0;
    for i in 0..4 {
        let target = total / 8 * (2 * i + 1);
        while file_id < files.len() && target >= start + files[file_id].data.len() {
            start += files[file_id].data.len();
            file_id += 1;
        }
        let Some(file) = files.get(file_id) else {
            break;
        };
        let width = file.data.len().min(8192);
        // The common period of 4-, 8-, 16- and 28-byte trial transforms is 112.
        let offset = (target - start).min(file.data.len() - width) / 112 * 112;
        out.push(Entry {
            path: format!("p{i}"),
            data: file.data[offset..offset + width].to_vec(),
        });
    }
    out
}

pub(crate) fn select(files: &[Entry]) -> Result<Config, String> {
    let candidates = configs();
    let find = |name| {
        candidates
            .iter()
            .find(|c| c.id == name)
            .cloned()
            .ok_or_else(|| format!("missing selector candidate {name}"))
    };
    let base = find(BASE)?;
    let total = files.iter().map(|file| file.data.len()).sum::<usize>();
    if files.len() > 1 && sampled_duplicates(files, total) {
        return find(DEDUP);
    }
    if total < 192 * 1024 {
        return Ok(base);
    }
    let sample = samples(files, total);
    if sample.iter().map(|file| file.data.len()).sum::<usize>() < 8192 {
        return Ok(base);
    }
    let base_size = encode(&base, &sample)?.len();
    let mut best = base;
    let mut size = base_size;
    // Apply typed transforms only to single streams. Test the actual candidate
    // output so unusual bytes get a chance to disprove the proposed structure.
    if files.len() == 1 {
        for name in [NUMERIC, RECORDS] {
            let candidate = find(name)?;
            let trial = encode(&candidate, &sample)?.len();
            if trial < size && trial * 100 <= base_size * 92 {
                best = candidate;
                size = trial;
            }
        }
    }
    let store = find(STORE)?;
    let stored_size = encode(&store, &sample)?.len();
    if size * 100 >= stored_size * 99 {
        return Ok(store);
    }
    Ok(best)
}

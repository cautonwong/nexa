use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct EntropyBlock {
    pub offset: usize,
    pub length: usize,
    pub shannon_entropy: f64,
    pub classification: &'static str,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ExtractedString {
    pub offset: usize,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DiffRange {
    pub offset: usize,
    pub length: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct BinaryDiffReport {
    pub len_a: usize,
    pub len_b: usize,
    pub differing_bytes: usize,
    pub diff_ratio_pct: f64,
    pub changed_ranges: Vec<DiffRange>,
}

/// Computes Shannon entropy (bits per byte, 0.0..=8.0) over fixed-size blocks.
/// Useful for locating encrypted/compressed firmware segments (>7.2 bits/byte).
pub fn compute_entropy_blocks(data: &[u8], block_size: usize) -> Vec<EntropyBlock> {
    let step = block_size.max(1);
    let mut out = Vec::new();
    for (idx, chunk) in data.chunks(step).enumerate() {
        let mut counts = [0u64; 256];
        for &b in chunk {
            counts[b as usize] += 1;
        }
        let n = chunk.len() as f64;
        let mut entropy = 0.0f64;
        for &c in &counts {
            if c > 0 {
                let p = (c as f64) / n;
                entropy -= p * p.log2();
            }
        }
        let classification = if entropy < 0.5 {
            "empty/padding"
        } else if entropy >= 7.2 {
            "packed/encrypted"
        } else {
            "code/data"
        };
        out.push(EntropyBlock {
            offset: idx * step,
            length: chunk.len(),
            shannon_entropy: (entropy * 1000.0).round() / 1000.0,
            classification,
        });
    }
    out
}

/// Extracts printable ASCII strings of at least `min_len` bytes along with their byte offsets.
pub fn extract_strings(data: &[u8], min_len: usize, max_results: usize) -> Vec<ExtractedString> {
    let min_l = min_len.max(1);
    let mut out = Vec::new();
    let mut start: Option<usize> = None;

    for (i, &b) in data.iter().enumerate() {
        let printable = (0x20..=0x7E).contains(&b);
        if printable {
            if start.is_none() {
                start = Some(i);
            }
        } else if let Some(s) = start.take() {
            if i - s >= min_l {
                out.push(ExtractedString {
                    offset: s,
                    value: String::from_utf8_lossy(&data[s..i]).into_owned(),
                });
                if out.len() >= max_results {
                    return out;
                }
            }
        }
    }
    if let Some(s) = start {
        if data.len() - s >= min_l && out.len() < max_results {
            out.push(ExtractedString {
                offset: s,
                value: String::from_utf8_lossy(&data[s..]).into_owned(),
            });
        }
    }
    out
}

/// Computes a byte-level diff summary and coalesced changed-offset ranges between two binary images.
pub fn diff_binaries(a: &[u8], b: &[u8]) -> BinaryDiffReport {
    let max_len = a.len().max(b.len());
    let mut differing_bytes = 0usize;
    let mut ranges = Vec::new();
    let mut run_start: Option<usize> = None;

    for i in 0..max_len {
        let same = a.get(i) == b.get(i);
        if !same {
            differing_bytes += 1;
            if run_start.is_none() {
                run_start = Some(i);
            }
        } else if let Some(start) = run_start.take() {
            ranges.push(DiffRange {
                offset: start,
                length: i - start,
            });
        }
    }
    if let Some(start) = run_start {
        ranges.push(DiffRange {
            offset: start,
            length: max_len - start,
        });
    }

    let diff_ratio_pct = if max_len == 0 {
        0.0
    } else {
        ((differing_bytes as f64) * 100.0 / (max_len as f64) * 100.0).round() / 100.0
    };

    BinaryDiffReport {
        len_a: a.len(),
        len_b: b.len(),
        differing_bytes,
        diff_ratio_pct,
        changed_ranges: ranges,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzes_shannon_entropy_extracts_strings_and_diffs_firmware_images() {
        // Block 0: 256 zero bytes (entropy 0.0 -> empty/padding)
        // Block 1: all 256 distinct byte values (entropy 8.0 -> packed/encrypted)
        let mut fw_a = vec![0u8; 256];
        fw_a.extend((0u8..=255u8).collect::<Vec<u8>>());
        fw_a.extend_from_slice(b"\x00NEXA_FW_v4.5.0\x00DLT645_OK\x00");

        let blocks = compute_entropy_blocks(&fw_a, 256);
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0].shannon_entropy, 0.0);
        assert_eq!(blocks[0].classification, "empty/padding");
        assert_eq!(blocks[1].shannon_entropy, 8.0);
        assert_eq!(blocks[1].classification, "packed/encrypted");

        let strs = extract_strings(&fw_a, 6, 16);
        assert!(strs.iter().any(|s| s.value == "NEXA_FW_v4.5.0"));
        assert!(strs.iter().any(|s| s.value == "DLT645_OK"));

        let mut fw_b = fw_a.clone();
        fw_b[10] = 0xAA;
        fw_b[11] = 0xBB;
        fw_b[200] = 0xFF;
        let diff = diff_binaries(&fw_a, &fw_b);
        assert_eq!(diff.differing_bytes, 3);
        assert_eq!(
            diff.changed_ranges,
            vec![
                DiffRange { offset: 10, length: 2 },
                DiffRange { offset: 200, length: 1 },
            ]
        );
    }
}

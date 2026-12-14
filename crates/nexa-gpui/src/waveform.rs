//! High-Frequency Waveform Decimation (LTTB & Min-Max Spike Envelope) & Oscilloscope Trigger Engine.
//!
//! Grounded in native Rust telemetry viewers (Rerun.io / Saleae Logic 2):
//! - [`downsample_lttb`]: exact Largest-Triangle-Three-Buckets decimation reducing 100k+
//!   sensor/meter samples to a fixed GPU pixel budget while preserving visual shape.
//! - [`downsample_minmax_envelope`]: guarantees exact per-bucket `(min, max)` preservation so
//!   single-sample transient voltage/current spikes are NEVER averaged away at 120fps.
//! - [`find_edge_trigger`]: rising/falling edge trigger with hysteresis for jitter-free
//!   oscilloscope waveform locking.

use serde::{Deserialize, Serialize};

/// Single time-series waveform sample.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SamplePoint {
    pub t_ms: f64,
    pub value: f64,
}

/// Per-pixel-column min/max envelope preserving transient glitches without aliasing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EnvelopeBucket {
    pub t_start_ms: f64,
    pub t_end_ms: f64,
    pub min_value: f64,
    pub max_value: f64,
}

/// Oscilloscope trigger edge polarity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TriggerEdge {
    Rising,
    Falling,
}

/// Downsamples a time-series waveform using Largest-Triangle-Three-Buckets (LTTB)
/// to `threshold` points, always preserving the exact first and last samples.
pub fn downsample_lttb(data: &[SamplePoint], threshold: usize) -> Vec<SamplePoint> {
    if threshold >= data.len() || threshold < 3 {
        return data.to_vec();
    }

    let mut sampled = Vec::with_capacity(threshold);
    sampled.push(data[0]);

    let every = (data.len() - 2) as f64 / (threshold - 2) as f64;
    let mut a_idx: usize = 0;

    for i in 0..(threshold - 2) {
        // Compute average point for the *next* bucket.
        let avg_range_start = ((i + 1) as f64 * every).floor() as usize + 1;
        let avg_range_end = (((i + 2) as f64 * every).floor() as usize + 1).min(data.len());
        let avg_len = (avg_range_end - avg_range_start).max(1) as f64;
        let mut avg_x = 0.0;
        let mut avg_y = 0.0;
        for pt in &data[avg_range_start..avg_range_end] {
            avg_x += pt.t_ms;
            avg_y += pt.value;
        }
        avg_x /= avg_len;
        avg_y /= avg_len;

        // Find the point in the *current* bucket forming the largest triangle area.
        let range_offs = (i as f64 * every).floor() as usize + 1;
        let range_to = (((i + 1) as f64 * every).floor() as usize + 1).min(data.len() - 1);

        let pt_a = data[a_idx];
        let mut max_area = -1.0_f64;
        let mut next_a = range_offs;

        for (offset, pt) in data[range_offs..range_to].iter().enumerate() {
            let area = ((pt_a.t_ms - avg_x) * (pt.value - pt_a.value)
                - (pt_a.t_ms - pt.t_ms) * (avg_y - pt_a.value))
                .abs()
                * 0.5;
            if area > max_area {
                max_area = area;
                next_a = range_offs + offset;
            }
        }

        sampled.push(data[next_a]);
        a_idx = next_a;
    }

    if let Some(&last) = data.last() {
        sampled.push(last);
    }
    sampled
}

/// Computes exact per-bucket min/max envelope so single-sample spikes never disappear.
pub fn downsample_minmax_envelope(data: &[SamplePoint], buckets: usize) -> Vec<EnvelopeBucket> {
    if data.is_empty() || buckets == 0 {
        return Vec::new();
    }
    let b_count = buckets.min(data.len());
    let mut out = Vec::with_capacity(b_count);

    for i in 0..b_count {
        let start = (i * data.len()) / b_count;
        let end = (((i + 1) * data.len()) / b_count).max(start + 1).min(data.len());
        let slice = &data[start..end];
        let mut min_v = f64::INFINITY;
        let mut max_v = f64::NEG_INFINITY;
        for pt in slice {
            if pt.value < min_v {
                min_v = pt.value;
            }
            if pt.value > max_v {
                max_v = pt.value;
            }
        }
        let (Some(first), Some(last)) = (slice.first(), slice.last()) else {
            continue;
        };
        out.push(EnvelopeBucket {
            t_start_ms: first.t_ms,
            t_end_ms: last.t_ms,
            min_value: min_v,
            max_value: max_v,
        });
    }
    out
}

/// Locates the first oscilloscope edge trigger crossing `threshold` with noise `hysteresis`.
/// Returns the index of the triggered sample.
pub fn find_edge_trigger(
    data: &[SamplePoint],
    threshold: f64,
    edge: TriggerEdge,
    hysteresis: f64,
) -> Option<usize> {
    let h = hysteresis.abs();
    let mut armed = false;

    for (idx, pt) in data.iter().enumerate() {
        match edge {
            TriggerEdge::Rising => {
                if !armed && pt.value <= threshold - h {
                    armed = true;
                } else if armed && pt.value >= threshold {
                    return Some(idx);
                }
            }
            TriggerEdge::Falling => {
                if !armed && pt.value >= threshold + h {
                    armed = true;
                } else if armed && pt.value <= threshold {
                    return Some(idx);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lttb_and_minmax_envelope_preserve_single_sample_voltage_spike() {
        let mut wave: Vec<SamplePoint> = (0..10_000)
            .map(|i| SamplePoint {
                t_ms: i as f64 * 0.1,
                value: 220.0 + (i as f64 * 0.05).sin() * 2.0,
            })
            .collect();
        // Inject a sharp 1-sample overvoltage transient at index 4_321.
        wave[4_321].value = 385.0;

        let lttb = downsample_lttb(&wave, 200);
        assert_eq!(lttb.len(), 200);
        assert_eq!(lttb.first().unwrap().t_ms, wave.first().unwrap().t_ms);
        assert_eq!(lttb.last().unwrap().t_ms, wave.last().unwrap().t_ms);
        assert!(
            lttb.iter().any(|p| p.value >= 380.0),
            "LTTB must retain the sharp 385V transient spike"
        );

        let env = downsample_minmax_envelope(&wave, 100);
        assert_eq!(env.len(), 100);
        assert!(
            env.iter().any(|b| (b.max_value - 385.0).abs() < 1e-6),
            "MinMax envelope must preserve exact 385.0V peak"
        );
    }

    #[test]
    fn edge_trigger_rejects_noise_with_hysteresis_and_locks_true_rising_edge() {
        let samples = vec![
            SamplePoint { t_ms: 0.0, value: 219.8 }, // within hysteresis band (220 - 1.0 = 219.0) -> not armed
            SamplePoint { t_ms: 1.0, value: 220.2 }, // jitter across threshold without arming -> ignored
            SamplePoint { t_ms: 2.0, value: 218.5 }, // drops below 219.0 -> armed!
            SamplePoint { t_ms: 3.0, value: 219.5 },
            SamplePoint { t_ms: 4.0, value: 220.5 }, // true rising crossing -> triggers at idx 4
        ];
        assert_eq!(find_edge_trigger(&samples, 220.0, TriggerEdge::Rising, 1.0), Some(4));
    }
}

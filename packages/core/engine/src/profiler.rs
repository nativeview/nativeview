use std::collections::VecDeque;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use nativeview_abi::{DurationUs, FrameId};

/// Exact microsecond breakdown across every pipeline stage so performance stays measurable.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct FrameTiming {
    pub frame_id: FrameId,
    pub op_count: u32,
    pub mutation_count: u32,
    pub reconcile_us: DurationUs,
    pub encode_us: DurationUs,
    pub decode_us: DurationUs,
    pub layout_us: DurationUs,
    pub diff_us: DurationUs,
    pub mount_us: DurationUs,
}

impl FrameTiming {
    pub fn total_us(&self) -> u64 {
        self.reconcile_us.0
            + self.encode_us.0
            + self.decode_us.0
            + self.layout_us.0
            + self.diff_us.0
            + self.mount_us.0
    }
}

pub struct FrameProfiler {
    capacity: usize,
    frames: VecDeque<FrameTiming>,
}

impl FrameProfiler {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            frames: VecDeque::with_capacity(capacity.max(1)),
        }
    }

    pub fn record(&mut self, timing: FrameTiming) {
        if self.frames.len() == self.capacity {
            self.frames.pop_front();
        }
        self.frames.push_back(timing);
    }

    pub fn frames(&self) -> &VecDeque<FrameTiming> {
        &self.frames
    }

    pub fn p50_total_us(&self) -> u64 {
        self.percentile(0.50)
    }

    pub fn p99_total_us(&self) -> u64 {
        self.percentile(0.99)
    }

    fn percentile(&self, p: f64) -> u64 {
        if self.frames.is_empty() {
            return 0;
        }
        let mut totals: Vec<u64> = self.frames.iter().map(FrameTiming::total_us).collect();
        totals.sort_unstable();
        let idx = ((totals.len() - 1) as f64 * p).round() as usize;
        totals[idx.min(totals.len() - 1)]
    }

    /// Exports recorded frames in Chrome Trace Event Format (loadable directly in Perfetto UI).
    pub fn to_chrome_trace_json(&self) -> String {
        if self.frames.is_empty() {
            return "[]".to_owned();
        }
        let mut out = String::with_capacity(self.frames.len() * 6 * 120 + 4);
        out.push_str("[\n");
        let mut cursor_ts = 0u64;
        let mut first = true;
        for f in &self.frames {
            let stages = [
                ("rust.reconcile", f.reconcile_us.0, 1u32),
                ("abi.encode", f.encode_us.0, 1u32),
                ("backend.decode", f.decode_us.0, 2u32),
                ("backend.layout", f.layout_us.0, 2u32),
                ("backend.diff", f.diff_us.0, 2u32),
                ("backend.mount", f.mount_us.0, 3u32),
            ];
            for (name, dur, tid) in stages {
                if !first {
                    out.push_str(",\n");
                }
                first = false;
                out.push_str("  {\n    \"name\": \"");
                write_json_escaped(&mut out, name);
                let _ = write!(
                    out,
                    "\",\n    \"cat\": \"nv.frame\",\n    \"ph\": \"X\",\n    \"ts\": {cursor_ts},\n    \"dur\": {dur},\n    \"pid\": 1,\n    \"tid\": {tid}\n  }}"
                );
                cursor_ts += dur.max(1);
            }
            cursor_ts += 100;
        }
        out.push_str("\n]");
        out
    }
}

fn write_json_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
}

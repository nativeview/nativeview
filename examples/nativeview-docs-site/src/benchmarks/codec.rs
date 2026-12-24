//! Compact XXH64-checked binary codec for `data/benchmarks.<h>.nv-data` (`NV_BNCH_DATA`).
//!
//! Native/SSR hosts populate [`BenchmarksDataset`] from the build-time embedded
//! `benchmarks/baseline.json` + `benchmarks/history.jsonl` tables and serialize
//! `data/benchmarks.<h>.nv-data` during SSG; `wasm32` browser builds never embed those tables and
//! decode `data/benchmarks.<h>.nv-data` on demand.

use std::fmt;

use nativeview_codec::{ByteReader, ByteWriter, CodecError, DEFAULT_MAX_BYTES};
use nativeview_hash::xxh64;

/// 16-byte ASCII magic header identifying a binary benchmarks dataset (`*.nv-data`).
pub const BENCHMARKS_DATA_MAGIC: &[u8; 16] = b"NV_BNCH_DATA\0\0\0\0";
/// Current binary wire format version for [`BenchmarksDataset`].
pub const BENCHMARKS_DATA_VERSION: u16 = 1;

const HEADER_BYTES: usize = 16 + 2 + 2;
const CHECKSUM_BYTES: usize = 8;

/// Error returned while encoding or decoding a binary `benchmarks.<h>.nv-data` buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BenchmarksDataError {
    TooShort,
    InvalidMagic,
    UnsupportedVersion(u16),
    ChecksumMismatch { expected: u64, actual: u64 },
    Codec(CodecError),
}

impl From<CodecError> for BenchmarksDataError {
    fn from(err: CodecError) -> Self {
        Self::Codec(err)
    }
}

impl fmt::Display for BenchmarksDataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => f.write_str("benchmarks dataset buffer too short"),
            Self::InvalidMagic => f.write_str("benchmarks dataset invalid magic header"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported benchmarks dataset version {v}"),
            Self::ChecksumMismatch { expected, actual } => write!(
                f,
                "benchmarks dataset XXH64 checksum mismatch (expected {expected:#018x}, got {actual:#018x})"
            ),
            Self::Codec(e) => write!(f, "benchmarks dataset codec error: {e}"),
        }
    }
}

impl std::error::Error for BenchmarksDataError {}

#[derive(Debug, Clone, PartialEq)]
pub struct BaselineEntry {
    pub key: String,
    pub name: String,
    pub group: String,
    pub suite: String,
    pub median_ns: f64,
    pub ops_per_sec: Option<f64>,
    pub tolerance_pct: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BenchHistoryMetric {
    pub key: String,
    pub value: f64,
    pub unit: String,
    pub budget: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BenchHistorySnapshot {
    pub date: String,
    pub short_date: String,
    pub commit: String,
    pub kind: String,
    pub machine_id: String,
    pub machine_label: String,
    pub metrics: Vec<BenchHistoryMetric>,
}

/// Complete owned benchmarks baseline + history dataset used by `/` and `/benchmarks`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BenchmarksDataset {
    pub generated_at: String,
    pub commit: String,
    pub machine: String,
    pub machine_id: String,
    pub baseline: Vec<BaselineEntry>,
    pub history: Vec<BenchHistorySnapshot>,
}

fn write_opt_f64(w: &mut ByteWriter, v: Option<f64>) {
    match v {
        Some(n) => {
            w.write_bool(true);
            w.write_f64(n);
        }
        None => w.write_bool(false),
    }
}

fn read_opt_f64(r: &mut ByteReader<'_>) -> Result<Option<f64>, BenchmarksDataError> {
    if r.read_bool()? {
        Ok(Some(r.read_f64()?))
    } else {
        Ok(None)
    }
}

fn write_str(w: &mut ByteWriter, s: &str) -> Result<(), BenchmarksDataError> {
    w.write_str(s)?;
    Ok(())
}

fn read_str(r: &mut ByteReader<'_>) -> Result<String, BenchmarksDataError> {
    Ok(r.read_string(DEFAULT_MAX_BYTES)?)
}

impl BenchmarksDataset {
    /// Serializes this dataset into an XXH64-checksummed `*.nv-data` binary payload.
    pub fn encode(&self) -> Result<Vec<u8>, BenchmarksDataError> {
        let mut w = ByteWriter::with_capacity(32 * 1024);
        w.write_raw(BENCHMARKS_DATA_MAGIC);
        w.write_u16(BENCHMARKS_DATA_VERSION);
        w.write_u16(0);

        write_str(&mut w, &self.generated_at)?;
        write_str(&mut w, &self.commit)?;
        write_str(&mut w, &self.machine)?;
        write_str(&mut w, &self.machine_id)?;

        w.write_u32(u32::try_from(self.baseline.len()).unwrap_or(u32::MAX));
        for e in &self.baseline {
            write_str(&mut w, &e.key)?;
            write_str(&mut w, &e.name)?;
            write_str(&mut w, &e.group)?;
            write_str(&mut w, &e.suite)?;
            w.write_f64(e.median_ns);
            write_opt_f64(&mut w, e.ops_per_sec);
            w.write_f64(e.tolerance_pct);
        }

        w.write_u32(u32::try_from(self.history.len()).unwrap_or(u32::MAX));
        for s in &self.history {
            write_str(&mut w, &s.date)?;
            write_str(&mut w, &s.short_date)?;
            write_str(&mut w, &s.commit)?;
            write_str(&mut w, &s.kind)?;
            write_str(&mut w, &s.machine_id)?;
            write_str(&mut w, &s.machine_label)?;
            w.write_u32(u32::try_from(s.metrics.len()).unwrap_or(u32::MAX));
            for m in &s.metrics {
                write_str(&mut w, &m.key)?;
                w.write_f64(m.value);
                write_str(&mut w, &m.unit)?;
                write_opt_f64(&mut w, m.budget);
            }
        }

        let checksum = xxh64(w.as_slice(), 0);
        w.write_u64(checksum);
        Ok(w.into_bytes())
    }

    /// Validates the magic header, version, and trailing XXH64 checksum, then decodes the dataset.
    pub fn decode(bytes: &[u8]) -> Result<Self, BenchmarksDataError> {
        if bytes.len() < HEADER_BYTES + CHECKSUM_BYTES {
            return Err(BenchmarksDataError::TooShort);
        }
        let body_len = bytes.len() - CHECKSUM_BYTES;
        let expected = u64::from_le_bytes(
            bytes[body_len..]
                .try_into()
                .map_err(|_| BenchmarksDataError::TooShort)?,
        );
        let actual = xxh64(&bytes[..body_len], 0);
        if expected != actual {
            return Err(BenchmarksDataError::ChecksumMismatch { expected, actual });
        }

        let mut r = ByteReader::new(&bytes[..body_len]);
        let magic = r.read_exact(16)?;
        if magic != BENCHMARKS_DATA_MAGIC {
            return Err(BenchmarksDataError::InvalidMagic);
        }
        let version = r.read_u16()?;
        if version != BENCHMARKS_DATA_VERSION {
            return Err(BenchmarksDataError::UnsupportedVersion(version));
        }
        r.expect_zero(2)?;

        let generated_at = read_str(&mut r)?;
        let commit = read_str(&mut r)?;
        let machine = read_str(&mut r)?;
        let machine_id = read_str(&mut r)?;

        let base_len = r.read_len(10_000, 1)?;
        let mut baseline = Vec::with_capacity(base_len);
        for _ in 0..base_len {
            baseline.push(BaselineEntry {
                key: read_str(&mut r)?,
                name: read_str(&mut r)?,
                group: read_str(&mut r)?,
                suite: read_str(&mut r)?,
                median_ns: r.read_f64()?,
                ops_per_sec: read_opt_f64(&mut r)?,
                tolerance_pct: r.read_f64()?,
            });
        }

        let hist_len = r.read_len(10_000, 1)?;
        let mut history = Vec::with_capacity(hist_len);
        for _ in 0..hist_len {
            let date = read_str(&mut r)?;
            let short_date = read_str(&mut r)?;
            let commit = read_str(&mut r)?;
            let kind = read_str(&mut r)?;
            let machine_id = read_str(&mut r)?;
            let machine_label = read_str(&mut r)?;
            let m_len = r.read_len(10_000, 1)?;
            let mut metrics = Vec::with_capacity(m_len);
            for _ in 0..m_len {
                metrics.push(BenchHistoryMetric {
                    key: read_str(&mut r)?,
                    value: r.read_f64()?,
                    unit: read_str(&mut r)?,
                    budget: read_opt_f64(&mut r)?,
                });
            }
            history.push(BenchHistorySnapshot {
                date,
                short_date,
                commit,
                kind,
                machine_id,
                machine_label,
                metrics,
            });
        }

        r.finish()?;
        Ok(Self {
            generated_at,
            commit,
            machine,
            machine_id,
            baseline,
            history,
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::benchmarks::data::benchmarks_dataset;

    #[test]
    fn benchmarks_dataset_round_trip_and_checksum() {
        let original = benchmarks_dataset();
        let bytes = original.encode().expect("encode benchmarks dataset");
        let decoded = BenchmarksDataset::decode(&bytes).expect("decode benchmarks dataset");
        assert_eq!(*original, decoded);

        let mut corrupted = bytes.clone();
        corrupted[HEADER_BYTES + 1] ^= 0xff;
        assert!(matches!(
            BenchmarksDataset::decode(&corrupted),
            Err(BenchmarksDataError::ChecksumMismatch { .. })
        ));
    }
}

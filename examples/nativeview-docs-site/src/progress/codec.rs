//! Compact XXH64-checked binary codec for `data/progress.<h>.nv-data` (`NV_PROG_DATA`).
//!
//! Native/SSR hosts populate [`ProgressDataset`] from the build-time embedded `docs/progress.json`
//! tables and serialize `data/progress.<h>.nv-data` during SSG; `wasm32` browser builds never embed
//! `progress.json` tables and decode `data/progress.<h>.nv-data` on demand.

use std::fmt;

use nativeview_codec::{ByteReader, ByteWriter, CodecError, DEFAULT_MAX_BYTES};
use nativeview_hash::xxh64;

/// 16-byte ASCII magic header identifying a binary progress dataset (`*.nv-data`).
pub const PROGRESS_DATA_MAGIC: &[u8; 16] = b"NV_PROG_DATA\0\0\0\0";
/// Current binary wire format version for [`ProgressDataset`].
pub const PROGRESS_DATA_VERSION: u16 = 1;

const HEADER_BYTES: usize = 16 + 2 + 2;
const CHECKSUM_BYTES: usize = 8;

/// Error returned while encoding or decoding a binary `progress.<h>.nv-data` buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgressDataError {
    TooShort,
    InvalidMagic,
    UnsupportedVersion(u16),
    ChecksumMismatch { expected: u64, actual: u64 },
    Codec(CodecError),
}

impl From<CodecError> for ProgressDataError {
    fn from(err: CodecError) -> Self {
        Self::Codec(err)
    }
}

impl fmt::Display for ProgressDataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => f.write_str("progress dataset buffer too short"),
            Self::InvalidMagic => f.write_str("progress dataset invalid magic header"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported progress dataset version {v}"),
            Self::ChecksumMismatch { expected, actual } => write!(
                f,
                "progress dataset XXH64 checksum mismatch (expected {expected:#018x}, got {actual:#018x})"
            ),
            Self::Codec(e) => write!(f, "progress dataset codec error: {e}"),
        }
    }
}

impl std::error::Error for ProgressDataError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageEntry {
    pub area: String,
    pub id: String,
    pub level: String,
    pub disposition: String,
    pub summary: String,
    pub gaps: Vec<String>,
    pub loc: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleEntry {
    pub id: String,
    pub category: String,
    pub level: String,
    pub direct_spec: bool,
    pub leaves: Vec<(String, String)>,
    pub example_platforms: Vec<String>,
    pub disposition: String,
    pub summary: String,
    pub gaps: Vec<String>,
    pub loc: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressHistoryPoint {
    pub date: String,
    pub short_date: String,
    pub tracked_dirs: usize,
    pub crates: usize,
    pub modules: usize,
    pub hosts: usize,
    pub source_loc: u64,
    pub audited_total: usize,
    pub l0: usize,
    pub l1: usize,
    pub l2: usize,
    pub l3: usize,
    pub l4: usize,
    pub ui_t1_done: usize,
    pub ui_t1_total: usize,
    pub ui_t2_done: usize,
    pub ui_t2_total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiItem {
    pub section: String,
    pub id: String,
    pub name: String,
    pub status: String,
    pub evidence: String,
    pub edge_cases: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiTier {
    pub tier: u8,
    pub name: String,
    pub description: String,
    pub done: usize,
    pub partial: usize,
    pub missing: usize,
    pub planned: usize,
    pub total: usize,
    pub items: Vec<UiItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchTrap {
    pub id: u8,
    pub name: String,
    pub position: String,
    pub summary: String,
}

/// Complete owned progress & maturity dataset used by `/` and `/progress`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProgressDataset {
    pub updated: String,
    pub tracked_dirs: usize,
    pub cargo_crates: usize,
    pub total_loc: u64,
    pub module_count: usize,
    pub host_count: usize,
    pub direct_spec_modules: usize,
    pub verified_leaves: usize,
    pub cross_verified_leaves: usize,
    pub stub_leaves: usize,
    pub level_counts: [usize; 5],
    pub packages: Vec<PackageEntry>,
    pub modules: Vec<ModuleEntry>,
    pub history: Vec<ProgressHistoryPoint>,
    pub ui_tiers: Vec<UiTier>,
    pub traps: Vec<ArchTrap>,
    pub deferred: Vec<(String, String)>,
}

fn write_u32_usize(w: &mut ByteWriter, v: usize) {
    w.write_u32(u32::try_from(v).unwrap_or(u32::MAX));
}

fn read_u32_usize(r: &mut ByteReader<'_>) -> Result<usize, ProgressDataError> {
    Ok(r.read_u32()? as usize)
}

fn write_str(w: &mut ByteWriter, s: &str) -> Result<(), ProgressDataError> {
    w.write_str(s)?;
    Ok(())
}

fn read_str(r: &mut ByteReader<'_>) -> Result<String, ProgressDataError> {
    Ok(r.read_string(DEFAULT_MAX_BYTES)?)
}

fn write_str_vec(w: &mut ByteWriter, items: &[String]) -> Result<(), ProgressDataError> {
    write_u32_usize(w, items.len());
    for s in items {
        write_str(w, s)?;
    }
    Ok(())
}

fn read_str_vec(r: &mut ByteReader<'_>) -> Result<Vec<String>, ProgressDataError> {
    let len = r.read_len(10_000, 1)?;
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        out.push(read_str(r)?);
    }
    Ok(out)
}

impl ProgressDataset {
    /// Serializes this dataset into an XXH64-checksummed `*.nv-data` binary payload.
    pub fn encode(&self) -> Result<Vec<u8>, ProgressDataError> {
        let mut w = ByteWriter::with_capacity(32 * 1024);
        w.write_raw(PROGRESS_DATA_MAGIC);
        w.write_u16(PROGRESS_DATA_VERSION);
        w.write_u16(0);

        write_str(&mut w, &self.updated)?;
        write_u32_usize(&mut w, self.tracked_dirs);
        write_u32_usize(&mut w, self.cargo_crates);
        w.write_u64(self.total_loc);
        write_u32_usize(&mut w, self.module_count);
        write_u32_usize(&mut w, self.host_count);
        write_u32_usize(&mut w, self.direct_spec_modules);
        write_u32_usize(&mut w, self.verified_leaves);
        write_u32_usize(&mut w, self.cross_verified_leaves);
        write_u32_usize(&mut w, self.stub_leaves);
        for c in self.level_counts {
            write_u32_usize(&mut w, c);
        }

        write_u32_usize(&mut w, self.packages.len());
        for p in &self.packages {
            write_str(&mut w, &p.area)?;
            write_str(&mut w, &p.id)?;
            write_str(&mut w, &p.level)?;
            write_str(&mut w, &p.disposition)?;
            write_str(&mut w, &p.summary)?;
            write_str_vec(&mut w, &p.gaps)?;
            w.write_u32(p.loc);
        }

        write_u32_usize(&mut w, self.modules.len());
        for m in &self.modules {
            write_str(&mut w, &m.id)?;
            write_str(&mut w, &m.category)?;
            write_str(&mut w, &m.level)?;
            w.write_bool(m.direct_spec);
            write_u32_usize(&mut w, m.leaves.len());
            for (leaf, status) in &m.leaves {
                write_str(&mut w, leaf)?;
                write_str(&mut w, status)?;
            }
            write_str_vec(&mut w, &m.example_platforms)?;
            write_str(&mut w, &m.disposition)?;
            write_str(&mut w, &m.summary)?;
            write_str_vec(&mut w, &m.gaps)?;
            w.write_u32(m.loc);
        }

        write_u32_usize(&mut w, self.history.len());
        for h in &self.history {
            write_str(&mut w, &h.date)?;
            write_str(&mut w, &h.short_date)?;
            write_u32_usize(&mut w, h.tracked_dirs);
            write_u32_usize(&mut w, h.crates);
            write_u32_usize(&mut w, h.modules);
            write_u32_usize(&mut w, h.hosts);
            w.write_u64(h.source_loc);
            write_u32_usize(&mut w, h.audited_total);
            write_u32_usize(&mut w, h.l0);
            write_u32_usize(&mut w, h.l1);
            write_u32_usize(&mut w, h.l2);
            write_u32_usize(&mut w, h.l3);
            write_u32_usize(&mut w, h.l4);
            write_u32_usize(&mut w, h.ui_t1_done);
            write_u32_usize(&mut w, h.ui_t1_total);
            write_u32_usize(&mut w, h.ui_t2_done);
            write_u32_usize(&mut w, h.ui_t2_total);
        }

        write_u32_usize(&mut w, self.ui_tiers.len());
        for t in &self.ui_tiers {
            w.write_u8(t.tier);
            write_str(&mut w, &t.name)?;
            write_str(&mut w, &t.description)?;
            write_u32_usize(&mut w, t.done);
            write_u32_usize(&mut w, t.partial);
            write_u32_usize(&mut w, t.missing);
            write_u32_usize(&mut w, t.planned);
            write_u32_usize(&mut w, t.total);
            write_u32_usize(&mut w, t.items.len());
            for item in &t.items {
                write_str(&mut w, &item.section)?;
                write_str(&mut w, &item.id)?;
                write_str(&mut w, &item.name)?;
                write_str(&mut w, &item.status)?;
                write_str(&mut w, &item.evidence)?;
                write_str(&mut w, &item.edge_cases)?;
            }
        }

        write_u32_usize(&mut w, self.traps.len());
        for trap in &self.traps {
            w.write_u8(trap.id);
            write_str(&mut w, &trap.name)?;
            write_str(&mut w, &trap.position)?;
            write_str(&mut w, &trap.summary)?;
        }

        write_u32_usize(&mut w, self.deferred.len());
        for (id, reason) in &self.deferred {
            write_str(&mut w, id)?;
            write_str(&mut w, reason)?;
        }

        let checksum = xxh64(w.as_slice(), 0);
        w.write_u64(checksum);
        Ok(w.into_bytes())
    }

    /// Validates the magic header, version, and trailing XXH64 checksum, then decodes the dataset.
    pub fn decode(bytes: &[u8]) -> Result<Self, ProgressDataError> {
        if bytes.len() < HEADER_BYTES + CHECKSUM_BYTES {
            return Err(ProgressDataError::TooShort);
        }
        let body_len = bytes.len() - CHECKSUM_BYTES;
        let expected = u64::from_le_bytes(
            bytes[body_len..]
                .try_into()
                .map_err(|_| ProgressDataError::TooShort)?,
        );
        let actual = xxh64(&bytes[..body_len], 0);
        if expected != actual {
            return Err(ProgressDataError::ChecksumMismatch { expected, actual });
        }

        let mut r = ByteReader::new(&bytes[..body_len]);
        let magic = r.read_exact(16)?;
        if magic != PROGRESS_DATA_MAGIC {
            return Err(ProgressDataError::InvalidMagic);
        }
        let version = r.read_u16()?;
        if version != PROGRESS_DATA_VERSION {
            return Err(ProgressDataError::UnsupportedVersion(version));
        }
        r.expect_zero(2)?;

        let updated = read_str(&mut r)?;
        let tracked_dirs = read_u32_usize(&mut r)?;
        let cargo_crates = read_u32_usize(&mut r)?;
        let total_loc = r.read_u64()?;
        let module_count = read_u32_usize(&mut r)?;
        let host_count = read_u32_usize(&mut r)?;
        let direct_spec_modules = read_u32_usize(&mut r)?;
        let verified_leaves = read_u32_usize(&mut r)?;
        let cross_verified_leaves = read_u32_usize(&mut r)?;
        let stub_leaves = read_u32_usize(&mut r)?;
        let mut level_counts = [0usize; 5];
        for slot in &mut level_counts {
            *slot = read_u32_usize(&mut r)?;
        }

        let pkg_len = r.read_len(10_000, 1)?;
        let mut packages = Vec::with_capacity(pkg_len);
        for _ in 0..pkg_len {
            packages.push(PackageEntry {
                area: read_str(&mut r)?,
                id: read_str(&mut r)?,
                level: read_str(&mut r)?,
                disposition: read_str(&mut r)?,
                summary: read_str(&mut r)?,
                gaps: read_str_vec(&mut r)?,
                loc: r.read_u32()?,
            });
        }

        let mod_len = r.read_len(10_000, 1)?;
        let mut modules = Vec::with_capacity(mod_len);
        for _ in 0..mod_len {
            let id = read_str(&mut r)?;
            let category = read_str(&mut r)?;
            let level = read_str(&mut r)?;
            let direct_spec = r.read_bool()?;
            let leaves_len = r.read_len(1_000, 1)?;
            let mut leaves = Vec::with_capacity(leaves_len);
            for _ in 0..leaves_len {
                leaves.push((read_str(&mut r)?, read_str(&mut r)?));
            }
            let example_platforms = read_str_vec(&mut r)?;
            let disposition = read_str(&mut r)?;
            let summary = read_str(&mut r)?;
            let gaps = read_str_vec(&mut r)?;
            let loc = r.read_u32()?;
            modules.push(ModuleEntry {
                id,
                category,
                level,
                direct_spec,
                leaves,
                example_platforms,
                disposition,
                summary,
                gaps,
                loc,
            });
        }

        let hist_len = r.read_len(10_000, 1)?;
        let mut history = Vec::with_capacity(hist_len);
        for _ in 0..hist_len {
            history.push(ProgressHistoryPoint {
                date: read_str(&mut r)?,
                short_date: read_str(&mut r)?,
                tracked_dirs: read_u32_usize(&mut r)?,
                crates: read_u32_usize(&mut r)?,
                modules: read_u32_usize(&mut r)?,
                hosts: read_u32_usize(&mut r)?,
                source_loc: r.read_u64()?,
                audited_total: read_u32_usize(&mut r)?,
                l0: read_u32_usize(&mut r)?,
                l1: read_u32_usize(&mut r)?,
                l2: read_u32_usize(&mut r)?,
                l3: read_u32_usize(&mut r)?,
                l4: read_u32_usize(&mut r)?,
                ui_t1_done: read_u32_usize(&mut r)?,
                ui_t1_total: read_u32_usize(&mut r)?,
                ui_t2_done: read_u32_usize(&mut r)?,
                ui_t2_total: read_u32_usize(&mut r)?,
            });
        }

        let tiers_len = r.read_len(1_000, 1)?;
        let mut ui_tiers = Vec::with_capacity(tiers_len);
        for _ in 0..tiers_len {
            let tier = r.read_u8()?;
            let name = read_str(&mut r)?;
            let description = read_str(&mut r)?;
            let done = read_u32_usize(&mut r)?;
            let partial = read_u32_usize(&mut r)?;
            let missing = read_u32_usize(&mut r)?;
            let planned = read_u32_usize(&mut r)?;
            let total = read_u32_usize(&mut r)?;
            let items_len = r.read_len(10_000, 1)?;
            let mut items = Vec::with_capacity(items_len);
            for _ in 0..items_len {
                items.push(UiItem {
                    section: read_str(&mut r)?,
                    id: read_str(&mut r)?,
                    name: read_str(&mut r)?,
                    status: read_str(&mut r)?,
                    evidence: read_str(&mut r)?,
                    edge_cases: read_str(&mut r)?,
                });
            }
            ui_tiers.push(UiTier {
                tier,
                name,
                description,
                done,
                partial,
                missing,
                planned,
                total,
                items,
            });
        }

        let traps_len = r.read_len(1_000, 1)?;
        let mut traps = Vec::with_capacity(traps_len);
        for _ in 0..traps_len {
            traps.push(ArchTrap {
                id: r.read_u8()?,
                name: read_str(&mut r)?,
                position: read_str(&mut r)?,
                summary: read_str(&mut r)?,
            });
        }

        let def_len = r.read_len(1_000, 1)?;
        let mut deferred = Vec::with_capacity(def_len);
        for _ in 0..def_len {
            deferred.push((read_str(&mut r)?, read_str(&mut r)?));
        }

        r.finish()?;
        Ok(Self {
            updated,
            tracked_dirs,
            cargo_crates,
            total_loc,
            module_count,
            host_count,
            direct_spec_modules,
            verified_leaves,
            cross_verified_leaves,
            stub_leaves,
            level_counts,
            packages,
            modules,
            history,
            ui_tiers,
            traps,
            deferred,
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::progress::data::progress_dataset;

    #[test]
    fn progress_dataset_round_trip_and_checksum() {
        let original = progress_dataset();
        let bytes = original.encode().expect("encode progress dataset");
        let decoded = ProgressDataset::decode(&bytes).expect("decode progress dataset");
        assert_eq!(*original, decoded);

        let mut corrupted = bytes.clone();
        corrupted[HEADER_BYTES + 1] ^= 0xff;
        assert!(matches!(
            ProgressDataset::decode(&corrupted),
            Err(ProgressDataError::ChecksumMismatch { .. })
        ));
    }
}

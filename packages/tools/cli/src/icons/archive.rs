//! Bounded archive extractors for animated icon inputs: `.tgs` (gzipped Lottie), `.lottie`
//! (dotLottie v1/v2 ZIP archives), and `.tgz` / `.tar.gz` npm tarballs.

use std::io::Read;
use std::path::{Path, PathBuf};

use flate2::read::{DeflateDecoder, GzDecoder};
use nativeview_codec::{read_le_u16, read_le_u32};

use super::animated::MotionProfile;

const MAX_ZIP_ENTRIES: usize = 128;
pub(crate) const MAX_ENTRY_BYTES: usize = 8 * 1024 * 1024;
const MAX_ZIP_TOTAL_BYTES: usize = 32 * 1024 * 1024;
const MAX_TGZ_STREAM_BYTES: u64 = 256 * 1024 * 1024;
const MAX_TGZ_ENTRIES: usize = 16_384;
const MAX_TGZ_TOTAL_BYTES: usize = 128 * 1024 * 1024;

/// Returns `true` for non-Lottie catalog/package/schema JSON metadata files that should be
/// skipped when scanning animated icon directories or npm tarballs.
pub(crate) fn is_metadata_json(file_name: &str) -> bool {
    matches!(
        file_name,
        "manifest.json"
            | "package.json"
            | "metadata.json"
            | "catalog.json"
            | "release.json"
            | "tsconfig.json"
            | "composer.json"
    ) || file_name.ends_with(".icon.json")
        || file_name.ends_with(".schema.json")
}

pub(crate) fn collect_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
    {
        let p = entry.path();
        if p.is_dir() {
            collect_files_recursive(&p, out)?;
        } else if p.is_file() {
            out.push(p);
        }
    }
    Ok(())
}

pub(crate) fn extract_tgz_entries(tgz_bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    extract_tgz_entries_with_limits(
        tgz_bytes,
        MAX_TGZ_STREAM_BYTES,
        MAX_TGZ_ENTRIES,
        MAX_TGZ_TOTAL_BYTES,
    )
}

fn extract_tgz_entries_with_limits(
    tgz_bytes: &[u8],
    max_stream_bytes: u64,
    max_entries: usize,
    max_total_bytes: usize,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let gz = GzDecoder::new(tgz_bytes).take(max_stream_bytes);
    let mut archive = tar::Archive::new(gz);
    let mut raw_entries = Vec::new();
    let mut seen_entries = 0usize;
    let mut total_buffered = 0usize;
    let entries = archive
        .entries()
        .map_err(|e| format!("failed to read tar archive: {e}"))?;
    for entry_res in entries {
        seen_entries += 1;
        if seen_entries > max_entries {
            return Err(format!("tar archive entry count exceeds cap {max_entries}"));
        }
        let mut entry = entry_res.map_err(|e| format!("corrupt tar entry: {e}"))?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path_str = entry
            .path()
            .map_err(|e| format!("invalid tar entry path: {e}"))?
            .to_string_lossy()
            .replace('\\', "/");
        let is_anim = |ext: &str| {
            path_str
                .len()
                .checked_sub(ext.len())
                .and_then(|start| path_str.get(start..))
                .is_some_and(|tail| tail.eq_ignore_ascii_case(ext))
        };
        if !(is_anim(".json") || is_anim(".tgs") || is_anim(".lottie")) {
            continue;
        }
        let fname = path_str.rsplit('/').next().unwrap_or("");
        if fname.eq_ignore_ascii_case("package.json")
            || fname.eq_ignore_ascii_case("tsconfig.json")
            || fname.eq_ignore_ascii_case("manifest.json")
        {
            continue;
        }
        let mut buf = Vec::new();
        entry
            .by_ref()
            .take(MAX_ENTRY_BYTES as u64 + 1)
            .read_to_end(&mut buf)
            .map_err(|e| format!("failed reading {path_str}: {e}"))?;
        if buf.len() <= MAX_ENTRY_BYTES {
            total_buffered = total_buffered
                .checked_add(buf.len())
                .filter(|&n| n <= max_total_bytes)
                .ok_or_else(|| {
                    format!("tar archive buffered bytes exceed cap {max_total_bytes}")
                })?;
            raw_entries.push((path_str, buf));
        }
    }
    raw_entries.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(raw_entries)
}

pub(crate) fn decode_tgs_gzip(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut decoder = GzDecoder::new(bytes);
    let mut out = Vec::new();
    decoder
        .by_ref()
        .take(MAX_ENTRY_BYTES as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("invalid .tgs gzip stream: {e}"))?;
    if out.len() > MAX_ENTRY_BYTES {
        return Err(format!(".tgs uncompressed size exceeds {MAX_ENTRY_BYTES} bytes"));
    }
    Ok(out)
}

/// Extracts the primary Lottie animation JSON from a dotLottie v2 (`a/<id>.json` + `manifest.json`)
/// or v1 (`animations/<id>.json`) ZIP archive.
pub fn extract_dotlottie_json(zip_bytes: &[u8], motion: MotionProfile) -> Result<Vec<u8>, String> {
    let entries = read_zip_entries(zip_bytes)?;
    if entries.is_empty() {
        return Err("empty .lottie archive".into());
    }

    let mut manifest_ids: Vec<String> = Vec::new();
    if let Some((_, mbytes)) = entries
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("manifest.json"))
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(mbytes)
        && let Some(arr) = v.get("animations").and_then(serde_json::Value::as_array)
    {
        for anim in arr {
            if let Some(id) = anim.get("id").and_then(serde_json::Value::as_str) {
                manifest_ids.push(id.to_owned());
            }
        }
    }

    let contains_ci = |haystack: &str, needle: &str| -> bool {
        let nb = needle.as_bytes();
        nb.is_empty()
            || haystack
                .as_bytes()
                .windows(nb.len())
                .any(|w| w.eq_ignore_ascii_case(nb))
    };
    let ends_ci = |s: &str, suffix: &str| -> bool {
        s.len() >= suffix.len()
            && s.as_bytes()[s.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
    };
    let starts_ci = |s: &str, prefix: &str| -> bool {
        s.len() >= prefix.len()
            && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
    };

    let preferred_id = manifest_ids
        .iter()
        .find(|id| contains_ci(id, motion.tag()))
        .or_else(|| manifest_ids.first())
        .cloned();

    if let Some(id) = preferred_id {
        for cand in [
            format!("a/{id}.json"),
            format!("animations/{id}.json"),
            format!("{id}.json"),
        ] {
            if let Some((_, data)) = entries.iter().find(|(n, _)| n == &cand) {
                return Ok(data.clone());
            }
        }
    }

    let fallback = entries
        .iter()
        .find(|(n, _)| {
            (starts_ci(n, "a/") || starts_ci(n, "animations/"))
                && ends_ci(n, ".json")
                && contains_ci(n, motion.tag())
        })
        .or_else(|| {
            entries.iter().find(|(n, _)| {
                (starts_ci(n, "a/") || starts_ci(n, "animations/")) && ends_ci(n, ".json")
            })
        })
        .or_else(|| {
            entries
                .iter()
                .find(|(n, _)| ends_ci(n, ".json") && !n.eq_ignore_ascii_case("manifest.json"))
        });

    fallback
        .map(|(_, data)| data.clone())
        .ok_or_else(|| "no Lottie animation JSON found inside .lottie archive".into())
}

struct RawCursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> RawCursor<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.pos.checked_add(n).ok_or("ZIP offset overflow")?;
        let slice = self.buf.get(self.pos..end).ok_or("unexpected EOF in ZIP")?;
        self.pos = end;
        Ok(slice)
    }

    fn u16(&mut self) -> Result<u16, String> {
        read_le_u16(self.take(2)?, 0).ok_or_else(|| "unexpected EOF in ZIP".to_owned())
    }

    fn u32(&mut self) -> Result<u32, String> {
        read_le_u32(self.take(4)?, 0).ok_or_else(|| "unexpected EOF in ZIP".to_owned())
    }
}

/// Bounded pure-Rust ZIP reader supporting Stored (method 0) and Deflate (method 8) via `flate2`.
fn read_zip_entries(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    if bytes.len() < 22 {
        return Err("ZIP archive too short".into());
    }
    let search_start = bytes.len().saturating_sub(22 + 65_535);
    let eocd_pos = (search_start..=bytes.len() - 22)
        .rev()
        .find(|&pos| &bytes[pos..pos + 4] == b"PK\x05\x06")
        .ok_or("missing ZIP end-of-central-directory signature")?;

    let mut er = RawCursor::new(&bytes[eocd_pos + 4..]);
    let _disk = er.u16()?;
    let _cd_disk = er.u16()?;
    let _disk_entries = er.u16()?;
    let total_entries = er.u16()? as usize;
    let cd_size = er.u32()? as usize;
    let cd_offset = er.u32()? as usize;

    if total_entries > MAX_ZIP_ENTRIES {
        return Err(format!(
            "ZIP entry count {total_entries} exceeds cap {MAX_ZIP_ENTRIES}"
        ));
    }
    let cd_end = cd_offset
        .checked_add(cd_size)
        .filter(|&e| e <= eocd_pos)
        .ok_or("ZIP central directory out of bounds")?;

    let mut cd = RawCursor::new(&bytes[cd_offset..cd_end]);
    let mut out = Vec::with_capacity(total_entries);
    let mut total_uncomp: usize = 0;

    for _ in 0..total_entries {
        if cd.take(4)? != b"PK\x01\x02" {
            return Err("invalid ZIP central directory entry signature".into());
        }
        let _ver_made = cd.u16()?;
        let _ver_need = cd.u16()?;
        let _flags = cd.u16()?;
        let method = cd.u16()?;
        let _mtime = cd.u16()?;
        let _mdate = cd.u16()?;
        let _crc = cd.u32()?;
        let comp_size = cd.u32()? as usize;
        let uncomp_size = cd.u32()? as usize;
        let name_len = cd.u16()? as usize;
        let extra_len = cd.u16()? as usize;
        let comment_len = cd.u16()? as usize;
        let _disk_start = cd.u16()?;
        let _int_attr = cd.u16()?;
        let _ext_attr = cd.u32()?;
        let local_off = cd.u32()? as usize;

        let name_bytes = cd.take(name_len)?;
        let _ = cd.take(extra_len)?;
        let _ = cd.take(comment_len)?;

        let name = std::str::from_utf8(name_bytes)
            .map_err(|_| "ZIP entry name is not valid UTF-8")?
            .to_owned();
        if name.ends_with('/') {
            continue;
        }
        if uncomp_size > MAX_ENTRY_BYTES {
            return Err(format!(
                "ZIP entry {name:?} size {uncomp_size} exceeds cap {MAX_ENTRY_BYTES}"
            ));
        }
        if comp_size > MAX_ENTRY_BYTES {
            return Err(format!(
                "ZIP entry {name:?} compressed size {comp_size} exceeds cap {MAX_ENTRY_BYTES}"
            ));
        }
        if method == 0 && comp_size != uncomp_size {
            return Err(format!(
                "stored ZIP entry {name:?} compressed size {comp_size} != uncompressed size {uncomp_size}"
            ));
        }

        let lh_slice = bytes
            .get(local_off..)
            .ok_or("ZIP local header offset out of bounds")?;
        let mut lh = RawCursor::new(lh_slice);
        if lh.take(4)? != b"PK\x03\x04" {
            return Err(format!("invalid ZIP local header signature for {name:?}"));
        }
        let _ = lh.take(22)?;
        let lh_name_len = lh.u16()? as usize;
        let lh_extra_len = lh.u16()? as usize;
        let _ = lh.take(lh_name_len + lh_extra_len)?;
        let comp_data = lh.take(comp_size)?;

        let data = match method {
            0 => comp_data.to_vec(),
            8 => {
                let mut dec = DeflateDecoder::new(comp_data);
                let mut buf = Vec::with_capacity(uncomp_size.min(65_536));
                dec.by_ref()
                    .take(MAX_ENTRY_BYTES as u64 + 1)
                    .read_to_end(&mut buf)
                    .map_err(|e| format!("failed to deflate ZIP entry {name:?}: {e}"))?;
                if buf.len() > MAX_ENTRY_BYTES {
                    return Err(format!(
                        "deflated ZIP entry {name:?} exceeds cap {MAX_ENTRY_BYTES}"
                    ));
                }
                buf
            }
            other => {
                return Err(format!(
                    "unsupported ZIP compression method {other} for {name:?}"
                ));
            }
        };
        total_uncomp = total_uncomp
            .checked_add(data.len())
            .filter(|&n| n <= MAX_ZIP_TOTAL_BYTES)
            .ok_or_else(|| {
                format!("ZIP archive total decompressed size exceeds cap {MAX_ZIP_TOTAL_BYTES}")
            })?;
        out.push((name, data));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::animated::{
        compile_animated_input, compile_tgz_bytes, AnimatedPackOptions, MotionProfile,
    };
    use flate2::write::{DeflateEncoder, GzEncoder};
    use flate2::Compression;
    use nativeview_animated_icons::AnimatedIconPack;
    use std::io::Write;

    const SAMPLE_JSON: &str = r#"{
      "v": "5.12.0", "fr": 60, "ip": 0, "op": 60, "w": 24, "h": 24,
      "markers": [
        { "cm": "rest", "tm": 0, "dr": 0 },
        { "cm": "select", "tm": 0, "dr": 30 },
        { "cm": "active", "tm": 30, "dr": 0 }
      ],
      "slots": {
        "color.primary": { "p": { "a": 0, "k": [0.2, 0.4, 0.9, 1] } }
      },
      "layers": [{
        "ty": 4, "ind": 1, "ip": 0, "op": 60,
        "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[12,12]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
        "shapes": [{"ty":"gr","it":[
          {"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[14,14]}},
          {"ty":"fl","c":{"sid":"color.primary","a":0,"k":[0,0,0,1]},"o":{"a":0,"k":100},"r":1},
          {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
        ]}]
      }]
    }"#;

    fn build_test_zip(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for &(name, data, deflate) in files {
            let local_off = out.len() as u32;
            let (method, comp) = if deflate {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(data).expect("deflate");
                (8u16, enc.finish().expect("finish"))
            } else {
                (0u16, data.to_vec())
            };
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&comp);

            cd.extend_from_slice(b"PK\x01\x02");
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&local_off.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }
        let cd_off = out.len() as u32;
        let cd_size = cd.len() as u32;
        out.extend_from_slice(&cd);
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn packs_json_tgs_dotlottie_v2_and_tgz_with_auto_flags() {
        let dir = tempfile::tempdir().expect("tempdir");

        std::fs::write(dir.path().join("bell.json"), SAMPLE_JSON).expect("write json");
        std::fs::write(dir.path().join("bell-reverse.json"), SAMPLE_JSON).expect("write rev");

        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(SAMPLE_JSON.as_bytes()).expect("gz");
        std::fs::write(dir.path().join("arrow-right.tgs"), gz.finish().expect("fin"))
            .expect("write tgs");

        let manifest = br#"{"version":"2","animations":[{"id":"heart"}]}"#;
        let lottie_zip = build_test_zip(&[
            ("manifest.json", manifest, false),
            ("a/heart.json", SAMPLE_JSON.as_bytes(), true),
        ]);
        std::fs::write(dir.path().join("heart-strong.lottie"), &lottie_zip).expect("write lottie");
        std::fs::write(dir.path().join("heart-light.lottie"), &lottie_zip).expect("write light");

        let report = compile_animated_input(
            dir.path(),
            &AnimatedPackOptions {
                prefix_override: Some("sig".into()),
                license_spdx: "MIT".into(),
                motion: MotionProfile::Strong,
                strict: true,
                ..AnimatedPackOptions::default()
            },
        )
        .expect("compile dir");

        assert_eq!(report.packed_count, 3);
        let pack = AnimatedIconPack::parse(&report.bytes).expect("parse nvapack");
        let bell = pack.lookup_name("bell").expect("bell");
        assert!(bell.flags.stateful());
        assert!(bell.flags.has_slots());
        let arrow = pack.lookup_name("arrow-right").expect("arrow");
        assert!(arrow.flags.mirror_rtl());
        assert!(pack.lookup_name("heart").is_some());

        let v1_zip = build_test_zip(&[("animations/star.json", SAMPLE_JSON.as_bytes(), true)]);
        let mut tar_gz = GzEncoder::new(Vec::new(), Compression::default());
        {
            let mut tar_builder = tar::Builder::new(&mut tar_gz);
            let mut hdr = tar::Header::new_gnu();
            hdr.set_size(v1_zip.len() as u64);
            hdr.set_mode(0o644);
            hdr.set_cksum();
            tar_builder
                .append_data(&mut hdr, "package/icons/strong/star.lottie", v1_zip.as_slice())
                .expect("append tar");
            tar_builder.finish().expect("finish tar");
        }
        let tgz_bytes = tar_gz.finish().expect("finish gz");
        let tgz_report = compile_tgz_bytes(
            &tgz_bytes,
            &AnimatedPackOptions {
                license_spdx: "MIT".into(),
                motion: MotionProfile::Strong,
                strict: true,
                ..AnimatedPackOptions::default()
            },
        )
        .expect("compile tgz");
        assert_eq!(tgz_report.packed_count, 1);
        let tgz_pack = AnimatedIconPack::parse(&tgz_report.bytes).expect("parse tgz pack");
        assert_eq!(tgz_pack.prefix(), "generative-icons");
        assert!(tgz_pack.get("generative-icons:star").is_some());
    }

    #[test]
    fn zip_rejects_oversized_comp_size_stored_mismatch_and_cumulative_cap() {
        // 1. Crafted ZIP with oversized `comp_size` > MAX_ENTRY_BYTES even though `uncomp_size` is small.
        let mut zip = build_test_zip(&[("a/x.json", b"{}", false)]);
        let cd_pos = zip.windows(4).position(|w| w == b"PK\x01\x02").expect("cd");
        let oversized = (super::MAX_ENTRY_BYTES as u32) + 1;
        zip[cd_pos + 20..cd_pos + 24].copy_from_slice(&oversized.to_le_bytes());
        let err = super::read_zip_entries(&zip).unwrap_err();
        assert!(err.contains("compressed size"), "unexpected err: {err}");

        // 2. Stored (method 0) entry where comp_size != uncomp_size must be rejected.
        let mut zip_mismatch = build_test_zip(&[("a/x.json", b"{}", false)]);
        let cd_pos2 = zip_mismatch
            .windows(4)
            .position(|w| w == b"PK\x01\x02")
            .expect("cd2");
        zip_mismatch[cd_pos2 + 24..cd_pos2 + 28].copy_from_slice(&4u32.to_le_bytes());
        let err2 = super::read_zip_entries(&zip_mismatch).unwrap_err();
        assert!(err2.contains("compressed size"), "unexpected err2: {err2}");

        // 3. Cumulative decompressed bytes cap across entries (5 × 7 MiB = 35 MiB > 32 MiB cap).
        let big_blob = vec![b' '; 7 * 1024 * 1024];
        let zip_bomb = build_test_zip(&[
            ("a/1.json", &big_blob, true),
            ("a/2.json", &big_blob, true),
            ("a/3.json", &big_blob, true),
            ("a/4.json", &big_blob, true),
            ("a/5.json", &big_blob, true),
        ]);
        let err3 = super::read_zip_entries(&zip_bomb).unwrap_err();
        assert!(err3.contains("total decompressed size"), "unexpected err3: {err3}");
    }

    #[test]
    fn tgz_enforces_entry_count_buffered_bytes_and_stream_caps() {
        let mut tar_gz = GzEncoder::new(Vec::new(), Compression::default());
        {
            let mut tar_builder = tar::Builder::new(&mut tar_gz);
            for i in 0..4 {
                let payload = SAMPLE_JSON.as_bytes();
                let mut hdr = tar::Header::new_gnu();
                hdr.set_size(payload.len() as u64);
                hdr.set_mode(0o644);
                hdr.set_cksum();
                tar_builder
                    .append_data(&mut hdr, format!("package/icon-{i}.json"), payload)
                    .expect("append");
            }
            tar_builder.finish().expect("finish tar");
        }
        let tgz = tar_gz.finish().expect("finish gz");

        // Entry count cap.
        let err_entries = super::extract_tgz_entries_with_limits(&tgz, 1024 * 1024, 2, 1024 * 1024)
            .unwrap_err();
        assert!(err_entries.contains("entry count"), "{err_entries}");

        // Cumulative buffered bytes cap.
        let err_bytes = super::extract_tgz_entries_with_limits(&tgz, 1024 * 1024, 16, 128)
            .unwrap_err();
        assert!(err_bytes.contains("buffered bytes"), "{err_bytes}");

        // Gzip stream cap truncates oversized stream before full decompression.
        let err_stream = super::extract_tgz_entries_with_limits(&tgz, 512, 16, 1024 * 1024)
            .unwrap_err();
        assert!(!err_stream.is_empty());
    }
}

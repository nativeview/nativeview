//! Bounded archive extractors for animated icon inputs: `.tgs` (gzipped Lottie), `.lottie`
//! (dotLottie v1/v2 ZIP archives), and `.tgz` / `.tar.gz` npm tarballs.

use std::io::Read;
use std::path::{Path, PathBuf};

use flate2::read::{DeflateDecoder, GzDecoder};

use super::animated::MotionProfile;

const MAX_ZIP_ENTRIES: usize = 128;
pub(crate) const MAX_ENTRY_BYTES: usize = 8 * 1024 * 1024;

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
    let gz = GzDecoder::new(tgz_bytes);
    let mut archive = tar::Archive::new(gz);
    let mut raw_entries = Vec::new();
    let entries = archive
        .entries()
        .map_err(|e| format!("failed to read tar archive: {e}"))?;
    for entry_res in entries {
        let mut entry = entry_res.map_err(|e| format!("corrupt tar entry: {e}"))?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path_str = entry
            .path()
            .map_err(|e| format!("invalid tar entry path: {e}"))?
            .to_string_lossy()
            .replace('\\', "/");
        let lower = path_str.to_ascii_lowercase();
        if !(lower.ends_with(".json") || lower.ends_with(".tgs") || lower.ends_with(".lottie")) {
            continue;
        }
        let fname = lower.rsplit('/').next().unwrap_or("");
        if matches!(fname, "package.json" | "tsconfig.json" | "manifest.json") {
            continue;
        }
        let mut buf = Vec::new();
        entry
            .by_ref()
            .take(MAX_ENTRY_BYTES as u64 + 1)
            .read_to_end(&mut buf)
            .map_err(|e| format!("failed reading {path_str}: {e}"))?;
        if buf.len() <= MAX_ENTRY_BYTES {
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

    let preferred_id = manifest_ids
        .iter()
        .find(|id| id.to_ascii_lowercase().contains(motion.tag()))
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
            let l = n.to_ascii_lowercase();
            (l.starts_with("a/") || l.starts_with("animations/"))
                && l.ends_with(".json")
                && l.contains(motion.tag())
        })
        .or_else(|| {
            entries.iter().find(|(n, _)| {
                let l = n.to_ascii_lowercase();
                (l.starts_with("a/") || l.starts_with("animations/")) && l.ends_with(".json")
            })
        })
        .or_else(|| {
            entries.iter().find(|(n, _)| {
                let l = n.to_ascii_lowercase();
                l.ends_with(".json") && l != "manifest.json"
            })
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
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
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
}

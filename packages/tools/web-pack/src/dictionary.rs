//! RFC 9842 Compression Dictionaries (`Use-As-Dictionary` / `.dcb` Dictionary-Compressed Brotli)
//! delta generation and round-trip verification using pure-Rust `brotli`.
//!
//! Wire format (RFC 9842 §4 — `Content-Encoding: dcb`):
//! - 4-byte magic: `\xff\x44\x43\x42` (`0xff, 'D', 'C', 'B'`)
//! - 32-byte raw SHA-256 hash of the dictionary binary
//! - Raw Brotli stream compressed using the dictionary binary as an LZ77 custom dictionary

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use brotli::enc::backward_references::BrotliEncoderParams;
use brotli::enc::writer::{IntoIoWriter, StandardAlloc};
use brotli::interface::{PredictionModeContextMap, StaticCommand};
use brotli::{
    BrotliCompressCustomIoCustomDict, Decompressor, InputPair, InputReferenceMut, IntoIoReader,
};
use sha2::{Digest, Sha256};

use crate::cache::{BuildCache, CacheStats, step_cache_key, write_atomic};
use crate::compress::BROTLI_LGWIN;
use nativeview_web_delivery::manifest::DictionaryRecord;

static HISTORY_SEQ: AtomicU64 = AtomicU64::new(1);

/// Maximum Brotli `lgwin` used for RFC 9842 `.dcb` streams (16 MiB window).
pub const DCB_MAX_LGWIN: u32 = 24;

/// Computes the Brotli `lgwin` (`22..=24`) needed so the LZ77 window covers `dictionary_len`.
#[must_use]
pub fn effective_dcb_lgwin(dictionary_len: usize) -> u32 {
    let mut lgwin = BROTLI_LGWIN;
    while lgwin < DCB_MAX_LGWIN && dictionary_len > ((1usize << lgwin) - 16) {
        lgwin += 1;
    }
    lgwin.clamp(BROTLI_LGWIN, DCB_MAX_LGWIN)
}

/// RFC 9842 §4 magic prefix for Dictionary-Compressed Brotli (`dcb`).
pub const DCB_MAGIC: [u8; 4] = [0xff, 0x44, 0x43, 0x42];

/// Fixed header byte length (`4`-byte magic + `32`-byte SHA-256 dictionary digest).
pub const DCB_HEADER_LEN: usize = 36;

/// Default number of historical `.wasm` builds retained for `.dcb` delta generation.
pub const DEFAULT_DICTIONARY_HISTORY_LIMIT: usize = 5;

/// Default Brotli quality for `.dcb` delta compression.
pub const DCB_BROTLI_QUALITY: u32 = 11;

/// Configuration for generating RFC 9842 `.dcb` delta files against prior `.wasm` releases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictionaryOptions {
    /// Directory storing prior release `.wasm` binaries (created automatically if missing).
    pub history_dir: PathBuf,
    /// Maximum number of prior `.wasm` binaries to retain and generate deltas against (default 5).
    pub max_history: usize,
    /// Brotli quality (`0..=11`, default 11).
    pub quality: u32,
}

impl DictionaryOptions {
    /// Creates [`DictionaryOptions`] with the default history limit (`5`) and quality (`11`).
    pub fn new(history_dir: PathBuf) -> Self {
        Self {
            history_dir,
            max_history: DEFAULT_DICTIONARY_HISTORY_LIMIT,
            quality: DCB_BROTLI_QUALITY,
        }
    }
}

/// Computes the raw 32-byte SHA-256 digest of `bytes`.
#[must_use]
pub fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Computes the lowercase 64-character hex SHA-256 digest of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    encode_hex(&sha256_bytes(bytes))
}

/// Formats an RFC 9842 §2.2 `Available-Dictionary` Structured Field Byte Sequence header value
/// (`:<base64(sha256)>:`) for `dict_bytes`.
#[must_use]
pub fn available_dictionary_header(dict_bytes: &[u8]) -> String {
    let digest = sha256_bytes(dict_bytes);
    let b64 = base64::engine::general_purpose::STANDARD.encode(digest);
    format!(":{b64}:")
}

/// Parses an HTTP `Available-Dictionary` header value into a lowercase 64-hex SHA-256 string.
///
/// Accepts RFC 9842 / RFC 8941 §3.3.5 Byte Sequence Items (`:<base64>:` with optional RFC 8941
/// parameters like `:base64:;foo=bar`, rejecting inner whitespace) as well as raw 64-hex digests.
#[must_use]
pub fn parse_available_dictionary_header(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let Some(after_open) = trimmed.strip_prefix(':') {
        let (inner, after_close) = after_open.split_once(':')?;
        if inner.bytes().any(|b| b.is_ascii_whitespace()) || !valid_sf_parameters(after_close) {
            return None;
        }
        let decoded = base64::engine::general_purpose::STANDARD.decode(inner).ok()?;
        if decoded.len() == 32 {
            let mut arr = [0u8; 32];
            arr.copy_from_slice(&decoded);
            return Some(encode_hex(&arr));
        }
        return None;
    }
    if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(
            trimmed
                .bytes()
                .map(|b| char::from(b.to_ascii_lowercase()))
                .collect(),
        );
    }
    None
}

fn valid_sf_parameters(mut rest: &str) -> bool {
    while !rest.is_empty() {
        let Some(after_semi) = rest.strip_prefix(';') else {
            return false;
        };
        let after_sp = after_semi.trim_start_matches(' ');
        let Some(&first) = after_sp.as_bytes().first() else {
            return false;
        };
        if !(first.is_ascii_lowercase() || first == b'*') {
            return false;
        }
        let key_len = after_sp
            .bytes()
            .take_while(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'_' | b'-' | b'.' | b'*')
            })
            .count();
        rest = &after_sp[key_len..];
        if let Some(after_eq) = rest.strip_prefix('=') {
            if let Some(after_q) = after_eq.strip_prefix('"') {
                let bytes = after_q.as_bytes();
                let mut i = 0;
                let mut closed = false;
                while i < bytes.len() {
                    match bytes[i] {
                        b'\\' if i + 1 < bytes.len() && matches!(bytes[i + 1], b'"' | b'\\') => {
                            i += 2;
                        }
                        b'"' => {
                            rest = &after_q[i + 1..];
                            closed = true;
                            break;
                        }
                        0x20..=0x7e => i += 1,
                        _ => return false,
                    }
                }
                if !closed {
                    return false;
                }
            } else {
                let end = after_eq.find(';').unwrap_or(after_eq.len());
                let val = &after_eq[..end];
                if val.is_empty() || !val.bytes().all(|b| (0x21..=0x7e).contains(&b) && b != b',') {
                    return false;
                }
                rest = &after_eq[end..];
            }
        }
    }
    true
}

/// Compresses `target` against `dictionary` into an RFC 9842 `.dcb` payload, returning
/// `(dcb_bytes, dict_sha256_hex)`.
pub fn encode_dcb(target: &[u8], dictionary: &[u8], quality: u32) -> io::Result<(Vec<u8>, String)> {
    let dict_hash = sha256_bytes(dictionary);
    let dict_hex = encode_hex(&dict_hash);

    let mut out = Vec::with_capacity(DCB_HEADER_LEN + target.len() / 2);
    out.extend_from_slice(&DCB_MAGIC);
    out.extend_from_slice(&dict_hash);

    let lgwin = effective_dcb_lgwin(dictionary.len());
    let params = BrotliEncoderParams {
        quality: quality.min(11) as i32,
        lgwin: lgwin as i32,
        size_hint: target.len(),
        ..Default::default()
    };

    let mut reader = IntoIoReader(io::Cursor::new(target));
    let mut writer = IntoIoWriter(&mut out);
    let mut in_buf = vec![0u8; 16 * 1024];
    let mut out_buf = vec![0u8; 16 * 1024];
    let mut cb = noop_metablock_cb;

    BrotliCompressCustomIoCustomDict(
        &mut reader,
        &mut writer,
        &mut in_buf,
        &mut out_buf,
        &params,
        StandardAlloc::default(),
        &mut cb,
        dictionary,
        io::Error::new(io::ErrorKind::UnexpectedEof, "unexpected EOF encoding .dcb"),
    )?;

    Ok((out, dict_hex))
}

fn noop_metablock_cb(
    _: &mut PredictionModeContextMap<InputReferenceMut<'_>>,
    _: &mut [StaticCommand],
    _: InputPair<'_>,
    _: &mut StandardAlloc,
) {
}

/// Validates and decompresses an RFC 9842 `.dcb` payload using `dictionary`.
pub fn decode_dcb(dcb: &[u8], dictionary: &[u8]) -> io::Result<Vec<u8>> {
    if dcb.len() < DCB_HEADER_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("truncated .dcb stream ({} bytes < {DCB_HEADER_LEN})", dcb.len()),
        ));
    }
    if dcb[..4] != DCB_MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid .dcb magic header (expected \\xffDCB)",
        ));
    }
    let expected_hash = sha256_bytes(dictionary);
    if dcb[4..DCB_HEADER_LEN] != expected_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "dictionary SHA-256 mismatch for .dcb payload",
        ));
    }

    let dict_box = StandardAlloc::default().take_into_allocated(dictionary);
    let mut decompressor = Decompressor::new_with_custom_dict(
        io::Cursor::new(&dcb[DCB_HEADER_LEN..]),
        16 * 1024,
        dict_box,
    );
    let mut out = Vec::new();
    decompressor.read_to_end(&mut out)?;
    Ok(out)
}

trait AllocDictExt {
    fn take_into_allocated(
        &mut self,
        bytes: &[u8],
    ) -> <StandardAlloc as brotli::enc::Allocator<u8>>::AllocatedMemory;
}

impl AllocDictExt for StandardAlloc {
    fn take_into_allocated(
        &mut self,
        bytes: &[u8],
    ) -> <StandardAlloc as brotli::enc::Allocator<u8>>::AllocatedMemory {
        use brotli::enc::{Allocator, SliceWrapperMut};
        let mut cell = <StandardAlloc as Allocator<u8>>::alloc_cell(self, bytes.len());
        cell.slice_mut().copy_from_slice(bytes);
        cell
    }
}

/// Generates RFC 9842 `.dcb` delta files for `new_wasm` against up to `opts.max_history` prior
/// `.wasm` binaries stored in `opts.history_dir`, writes them into `<out_dir>/<assets_subdir>/`,
/// and records `new_wasm` into `opts.history_dir` (pruning entries beyond `max_history`).
#[allow(clippy::too_many_arguments)]
pub fn generate_wasm_dictionaries(
    new_wasm: &[u8],
    wasm_stem: &str,
    wasm_hash12: &str,
    out_dir: &Path,
    assets_subdir: &str,
    opts: &DictionaryOptions,
    cache: Option<&BuildCache>,
    cache_stats: &mut CacheStats,
) -> Result<Vec<DictionaryRecord>, String> {
    if opts.max_history == 0 {
        return Ok(Vec::new());
    }
    fs::create_dir_all(&opts.history_dir).map_err(|e| {
        format!(
            "failed to create dictionary history dir '{}': {e}",
            opts.history_dir.display()
        )
    })?;

    let new_sha256 = sha256_hex(new_wasm);
    let mut prior = load_history_entries(&opts.history_dir)?;

    let mut records = Vec::new();
    let mut seen_hashes = BTreeSet::new();
    seen_hashes.insert(new_sha256.clone());

    for entry in &prior {
        if records.len() >= opts.max_history {
            break;
        }
        if !seen_hashes.insert(entry.sha256.clone()) {
            continue;
        }
        let dcb_bytes = encode_dcb_cached(
            new_wasm,
            &entry.bytes,
            &entry.sha256,
            opts.quality,
            cache,
            cache_stats,
        )
        .map_err(|e| format!("failed to generate .dcb against {}: {e}", entry.sha256))?;

        let dict_short = &entry.sha256[..12];
        let filename = format!("{wasm_stem}.{wasm_hash12}.{dict_short}.dcb");
        let clean_sub = assets_subdir.trim_matches('/');
        let rel_path = if clean_sub.is_empty() {
            filename
        } else {
            format!("{clean_sub}/{filename}")
        };
        let dst = out_dir.join(&rel_path);
        if let Some(parent) = dst.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
        }
        fs::write(&dst, &dcb_bytes)
            .map_err(|e| format!("failed to write '{}': {e}", dst.display()))?;

        records.push(DictionaryRecord {
            dict_sha256: entry.sha256.clone(),
            dcb_path: rel_path,
            dcb_bytes: dcb_bytes.len() as u64,
        });
    }

    record_history_entry(&opts.history_dir, &mut prior, new_wasm, &new_sha256, opts.max_history)?;

    Ok(records)
}

fn encode_dcb_cached(
    target: &[u8],
    dictionary: &[u8],
    dict_sha256: &str,
    quality: u32,
    cache: Option<&BuildCache>,
    stats: &mut CacheStats,
) -> io::Result<Vec<u8>> {
    let Some(cache) = cache else {
        let (dcb, _) = encode_dcb(target, dictionary, quality)?;
        return Ok(dcb);
    };
    let lgwin = effective_dcb_lgwin(dictionary.len());
    let fingerprint = format!("dcb-v1-q{}-w{lgwin}-dict:{dict_sha256}", quality.min(11));
    let key = step_cache_key("dcb", target, &fingerprint);
    if let Some(hit) = cache.get("dcb", &key) {
        stats.dcb_hits += 1;
        return Ok(hit);
    }
    stats.dcb_misses += 1;
    let (dcb, _) = encode_dcb(target, dictionary, quality)?;
    let _ = cache.put("dcb", &key, &dcb);
    Ok(dcb)
}

struct HistoryEntry {
    sort_key: String,
    path: PathBuf,
    sha256: String,
    bytes: Vec<u8>,
}

fn load_history_entries(history_dir: &Path) -> Result<Vec<HistoryEntry>, String> {
    let mut entries = Vec::new();
    let dir = fs::read_dir(history_dir).map_err(|e| {
        format!("failed to read dictionary history dir '{}': {e}", history_dir.display())
    })?;
    for item in dir {
        let item = item.map_err(|e| format!("failed to read history entry: {e}"))?;
        let path = item.path();
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if file_name.starts_with('.')
            || !path.is_file()
            || path.extension().and_then(|e| e.to_str()) != Some("wasm")
        {
            continue;
        }
        let bytes = fs::read(&path)
            .map_err(|e| format!("failed to read history wasm '{}': {e}", path.display()))?;
        let sha256 = sha256_hex(&bytes);
        entries.push(HistoryEntry {
            sort_key: file_name.to_owned(),
            path,
            sha256,
            bytes,
        });
    }
    entries.sort_by(|a, b| b.sort_key.cmp(&a.sort_key));
    Ok(entries)
}

fn record_history_entry(
    history_dir: &Path,
    entries: &mut Vec<HistoryEntry>,
    new_wasm: &[u8],
    new_sha256: &str,
    max_history: usize,
) -> Result<(), String> {
    if !entries.iter().any(|e| e.sha256 == new_sha256) {
        let ts_nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let seq = HISTORY_SEQ.fetch_add(1, Ordering::Relaxed);
        let short = &new_sha256[..16];
        let name = format!("{ts_nanos:020}-{seq:08}-{short}.wasm");
        let dst = history_dir.join(&name);
        write_atomic(&dst, new_wasm)
            .map_err(|e| format!("failed to record history wasm '{}': {e}", dst.display()))?;
        entries.push(HistoryEntry {
            sort_key: name,
            path: dst,
            sha256: new_sha256.to_owned(),
            bytes: Vec::new(),
        });
        entries.sort_by(|a, b| b.sort_key.cmp(&a.sort_key));
    }

    for stale in entries.iter().skip(max_history) {
        let _ = fs::remove_file(&stale.path);
    }
    Ok(())
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compress::compress_brotli;

    /// Generates a deterministic pseudo-random binary resembling a compiled WASM payload so
    /// standalone Brotli cannot trivially compress it via repetition, while a slightly modified
    /// v2 version compresses dramatically smaller with v1 as an RFC 9842 dictionary.
    fn synthetic_wasm_binary(len: usize, seed: u64) -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        out.extend_from_slice(&[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]);
        let mut state = seed;
        while out.len() < len {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            out.push((state >> 56) as u8);
        }
        out
    }

    #[test]
    fn dcb_round_trip_validates_rfc9842_header_and_achieves_large_delta_savings() {
        let v1 = synthetic_wasm_binary(64 * 1024, 0xA1B2_C3D4_E5F6_0708);
        let mut v2 = v1.clone();
        // Modify ~1 KiB in the middle of a 64 KiB binary (typical incremental release edit).
        for (idx, b) in v2[20_000..21_024].iter_mut().enumerate() {
            *b = b.wrapping_add((idx as u8).wrapping_mul(17).wrapping_add(3));
        }

        let (dcb, dict_hex) = encode_dcb(&v2, &v1, 11).expect("encode dcb");
        assert_eq!(&dcb[..4], &DCB_MAGIC);
        assert_eq!(&dcb[4..36], &sha256_bytes(&v1));
        assert_eq!(dict_hex, sha256_hex(&v1));

        let decoded = decode_dcb(&dcb, &v1).expect("decode dcb");
        assert_eq!(decoded, v2, "RFC 9842 .dcb round-trip must be bit-exact");

        // Wrong dictionary must fail SHA-256 verification.
        assert!(decode_dcb(&dcb, &v2).is_err());

        // Standalone Brotli q11 on pseudo-random v2 stays near 64 KiB, while .dcb encodes only the
        // ~1 KiB delta + framing (< 10% of standalone .br!).
        let standalone_br = compress_brotli(&v2, 11).expect("standalone br");
        let ratio_pct = (dcb.len() as f64 / standalone_br.len() as f64) * 100.0;
        eprintln!(
            "RFC 9842 .dcb delta: {} bytes vs standalone q11 .br {} bytes ({:.2}% of .br, {:.2}% reduction)",
            dcb.len(),
            standalone_br.len(),
            ratio_pct,
            100.0 - ratio_pct,
        );
        assert!(
            dcb.len() * 5 < standalone_br.len(),
            "expected massive .dcb delta savings: dcb={} bytes vs standalone br={} bytes",
            dcb.len(),
            standalone_br.len()
        );
    }

    #[test]
    fn available_dictionary_header_roundtrips_rfc8941_byte_sequence() {
        let dict = b"dictionary-bytes-v1";
        let header = available_dictionary_header(dict);
        assert!(header.starts_with(':') && header.ends_with(':'));
        let parsed = parse_available_dictionary_header(&header).expect("parse header");
        assert_eq!(parsed, sha256_hex(dict));
        assert_eq!(
            parse_available_dictionary_header(&sha256_hex(dict)),
            Some(sha256_hex(dict))
        );
        // RFC 8941 §3.3.5: accept Item parameters after closing `:`, reject inner whitespace & lists.
        assert_eq!(
            parse_available_dictionary_header(&format!("{header};foo=bar;flag;q=\"a;b\"")),
            Some(sha256_hex(dict))
        );
        let inner = &header[1..header.len() - 1];
        assert!(parse_available_dictionary_header(&format!(": {inner}:")).is_none());
        assert!(parse_available_dictionary_header(&format!(":{inner} :")).is_none());
        assert!(parse_available_dictionary_header(&format!(":{} {}:", &inner[..4], &inner[4..])).is_none());
        assert!(parse_available_dictionary_header(&format!("{header}, {header}")).is_none());
        assert!(parse_available_dictionary_header(&format!("{header} trailing")).is_none());
        assert!(parse_available_dictionary_header(":not-valid-base64:").is_none());
        // `effective_dcb_lgwin` scales across 4 MiB / 8 MiB boundaries clamped to 22..=24.
        assert_eq!(effective_dcb_lgwin(1024), 22);
        assert_eq!(effective_dcb_lgwin((1 << 22) - 16), 22);
        assert_eq!(effective_dcb_lgwin((1 << 22) + 1), 23);
        assert_eq!(effective_dcb_lgwin((1 << 23) + 1), 24);
        assert_eq!(effective_dcb_lgwin(64 * 1024 * 1024), 24);
    }

    #[test]
    fn history_directory_generates_deltas_prunes_oldest_and_uses_step_cache() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let history_dir = tmp.path().join("history");
        let out_dir = tmp.path().join("dist");
        let cache = BuildCache::new(tmp.path().join("cache"));

        let opts = DictionaryOptions {
            history_dir: history_dir.clone(),
            max_history: 2,
            quality: 6,
        };

        let v1 = synthetic_wasm_binary(8192, 1);
        let mut v2 = v1.clone();
        v2[1000] ^= 0xff;
        let mut v3 = v2.clone();
        v3[2000] ^= 0xff;

        let mut stats = CacheStats::default();
        let r1 = generate_wasm_dictionaries(&v1, "app", "111111111111", &out_dir, "assets", &opts, Some(&cache), &mut stats).expect("v1");
        assert!(r1.is_empty());

        let r2 = generate_wasm_dictionaries(&v2, "app", "222222222222", &out_dir, "assets", &opts, Some(&cache), &mut stats).expect("v2");
        assert_eq!(r2.len(), 1);
        assert_eq!(r2[0].dict_sha256, sha256_hex(&v1));
        assert_eq!(stats.dcb_misses, 1);
        let dcb_disk = fs::read(out_dir.join(&r2[0].dcb_path)).expect("read dcb");
        assert_eq!(decode_dcb(&dcb_disk, &v1).expect("decode"), v2);

        let r2_again = generate_wasm_dictionaries(&v2, "app", "222222222222", &out_dir, "assets", &opts, Some(&cache), &mut stats).expect("v2 repeat");
        assert_eq!(r2_again, r2);
        assert_eq!(stats.dcb_hits, 1);

        let r3 = generate_wasm_dictionaries(&v3, "app", "333333333333", &out_dir, "assets", &opts, Some(&cache), &mut stats).expect("v3");
        assert_eq!(r3.len(), 2);
        let remaining_wasm = fs::read_dir(&history_dir)
            .expect("read history")
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("wasm"))
            .count();
        assert_eq!(remaining_wasm, 2, "history must be pruned to max_history=2");
    }
}

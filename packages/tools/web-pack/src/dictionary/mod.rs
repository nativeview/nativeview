//! RFC 9842 Compression Dictionaries (`Use-As-Dictionary` / `.dcb` Dictionary-Compressed Brotli)
//! delta generation and round-trip verification using pure-Rust `brotli`.
//!
//! Wire format (RFC 9842 §4 — `Content-Encoding: dcb`):
//! - 4-byte magic: `\xff\x44\x43\x42` (`0xff, 'D', 'C', 'B'`)
//! - 32-byte raw SHA-256 hash of the dictionary binary
//! - Raw Brotli stream compressed using the dictionary binary as an LZ77 custom dictionary

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use brotli::enc::backward_references::BrotliEncoderParams;
use brotli::enc::writer::{IntoIoWriter, StandardAlloc};
use brotli::interface::{PredictionModeContextMap, StaticCommand};
use brotli::{
    BrotliCompressCustomIoCustomDict, Decompressor, InputPair, InputReferenceMut, IntoIoReader,
};
use nativeview_hash::{hex_lower, sha256_bytes, sha256_hex};

use crate::PackError;
use crate::cache::{step_cache_key, write_atomic};
use crate::compress::BROTLI_LGWIN;
use crate::pack::AssetWriter;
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
            return Some(hex_lower(&arr));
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
                if val.is_empty()
                    || !val.bytes().all(|b| (0x21..=0x7e).contains(&b) && b != b',')
                {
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
    let dict_hex = hex_lower(&dict_hash);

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

/// Prior release `.wasm` binaries, newest first, that clients may still have in their caches.
pub struct DictionaryHistory {
    opts: DictionaryOptions,
    entries: Vec<HistoryEntry>,
}

struct HistoryEntry {
    /// Starts with the time of the build.
    name: String,
    sha256: String,
    bytes: Vec<u8>,
}

impl DictionaryHistory {
    /// Reads the binaries in `opts.history_dir`. A missing directory is an empty history.
    pub fn open(opts: &DictionaryOptions) -> Result<Self, String> {
        let mut history = Self { opts: opts.clone(), entries: Vec::new() };
        let dir = &opts.history_dir;
        let read = |e: io::Error| format!("cannot read history '{}': {e}", dir.display());
        let files = match fs::read_dir(dir) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(history),
            _ if opts.max_history == 0 => return Ok(history),
            files => files.map_err(read)?,
        };
        for file in files {
            let path = file.map_err(read)?.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.starts_with('.')
                || !path.is_file()
                || path.extension().and_then(|e| e.to_str()) != Some("wasm")
            {
                continue;
            }
            let bytes = match fs::read(&path) {
                // Another build has just dropped its oldest entry.
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                bytes => bytes.map_err(read)?,
            };
            history.entries.push(HistoryEntry {
                name: name.to_owned(),
                sha256: sha256_hex(&bytes),
                bytes,
            });
        }
        history.entries.sort_by(|a, b| b.name.cmp(&a.name));
        Ok(history)
    }

    /// Emits an RFC 9842 `.dcb` delta for `new_wasm` against each of the `max_history` latest
    /// binaries.
    pub fn emit_deltas(
        &self,
        new_wasm: &[u8],
        wasm_stem: &str,
        wasm_hash12: &str,
        writer: &mut AssetWriter<'_>,
    ) -> Result<Vec<DictionaryRecord>, PackError> {
        let mut seen = BTreeSet::from([sha256_hex(new_wasm)]);
        let prior = self.entries.iter().filter(|entry| seen.insert(entry.sha256.clone()));
        prior
            .take(self.opts.max_history)
            .map(|entry| {
                let dcb = encode_dcb_cached(new_wasm, entry, self.opts.quality, writer).map_err(
                    |e| format!("failed to generate .dcb against {}: {e}", entry.sha256),
                )?;
                let name = format!("{wasm_stem}.{wasm_hash12}.{}.dcb", &entry.sha256[..12]);
                Ok(DictionaryRecord {
                    dict_sha256: entry.sha256.clone(),
                    dcb_path: writer.emit_named(&name, &dcb)?,
                    dcb_bytes: dcb.len() as u64,
                })
            })
            .collect()
    }

    /// Adds `new_wasm` and drops the entries beyond `max_history`. Call it only for a build that
    /// can ship: a client never has the binary of a failed one.
    pub fn record(mut self, new_wasm: &[u8]) -> Result<(), String> {
        if self.opts.max_history == 0 {
            return Ok(());
        }
        let dir = &self.opts.history_dir;
        let sha256 = sha256_hex(new_wasm);
        if !self.entries.iter().any(|entry| entry.sha256 == sha256) {
            let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
            let seq = HISTORY_SEQ.fetch_add(1, Ordering::Relaxed);
            let name = format!("{time:020}-{seq:08}-{}.wasm", &sha256[..16]);
            write_atomic(&dir.join(&name), &[new_wasm])
                .map_err(|e| format!("cannot write history '{}': {e}", dir.display()))?;
            self.entries.push(HistoryEntry { name, sha256, bytes: Vec::new() });
            self.entries.sort_by(|a, b| b.name.cmp(&a.name));
        }
        for stale in self.entries.iter().skip(self.opts.max_history) {
            let _ = fs::remove_file(dir.join(&stale.name));
        }
        Ok(())
    }
}

fn encode_dcb_cached(
    target: &[u8],
    dictionary: &HistoryEntry,
    quality: u32,
    writer: &mut AssetWriter<'_>,
) -> io::Result<Vec<u8>> {
    let encode = || encode_dcb(target, &dictionary.bytes, quality).map(|(dcb, _)| dcb);
    let Some(cache) = writer.cache else {
        return encode();
    };
    let lgwin = effective_dcb_lgwin(dictionary.bytes.len());
    let fingerprint =
        format!("dcb-v1-q{}-w{lgwin}-dict:{}", quality.min(11), dictionary.sha256);
    let key = step_cache_key("dcb", target, &fingerprint);
    if let Some(hit) = cache.get("dcb", &key) {
        writer.stats.dcb_hits += 1;
        return Ok(hit);
    }
    writer.stats.dcb_misses += 1;
    let dcb = encode()?;
    let _ = cache.put("dcb", &key, &dcb);
    Ok(dcb)
}

//! Pure-Rust asset URI presets, policy evaluation, and deterministic PNG fixture generation.

use nativeview_assets::{asset_web_url, strip_asset_scheme};

/// Interactive preset exercising `asset://` URI resolution and security containment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssetPreset {
    /// Stable short identifier used for `test_id`s.
    pub id: &'static str,
    /// Human-readable label shown on preset chips.
    pub label: &'static str,
    /// Candidate `asset://` URI.
    pub uri: &'static str,
    /// Whether the preset points to a valid renderable PNG asset.
    pub is_image: bool,
    /// Short explanation of the policy rule demonstrated.
    pub note: &'static str,
}

/// Built-in presets covering valid bundled assets, percent-encoding, and rejected traversal/NUL paths.
pub const PRESETS: &[AssetPreset] = &[
    AssetPreset {
        id: "ocean",
        label: "Ocean PNG",
        uri: "asset://badges/ocean.png",
        is_image: true,
        note: "Valid bundled PNG resolved via BundleAssetSource / assets/badges/ocean.png",
    },
    AssetPreset {
        id: "amber-space",
        label: "Amber Tile (Space)",
        uri: "asset://badges/amber tile.png",
        is_image: true,
        note: "Spaces percent-encode cleanly to assets/badges/amber%20tile.png",
    },
    AssetPreset {
        id: "manifest",
        label: "Manifest Text",
        uri: "asset://manifest/info.txt",
        is_image: false,
        note: "Valid non-image text asset under bundle root",
    },
    AssetPreset {
        id: "traversal",
        label: "Reject: .. Traversal",
        uri: "asset://../secret.txt",
        is_image: false,
        note: "Parent-segment traversal is rejected identically on every platform",
    },
    AssetPreset {
        id: "backslash",
        label: "Reject: Backslash",
        uri: "asset://badges\\win.png",
        is_image: false,
        note: "Windows-style backslashes are rejected by the portable asset policy",
    },
    AssetPreset {
        id: "nul",
        label: "Reject: Embedded NUL",
        uri: "asset://badges/bad%00null.png",
        is_image: false,
        note: "Percent-encoded NUL bytes are rejected before touching the OS filesystem",
    },
];

/// Result of evaluating a candidate URI through `nativeview-assets`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyProbe {
    /// Stripped relative payload after `asset://`, if scheme matched.
    pub stripped: Option<String>,
    /// Resolved Web relative URL (`assets/<rel>`) or structured error summary.
    pub web_url: Result<String, String>,
}

/// Evaluates `uri` through [`strip_asset_scheme`] and [`asset_web_url`].
pub fn evaluate_uri(uri: &str) -> PolicyProbe {
    let stripped = strip_asset_scheme(uri).map(str::to_owned);
    let web_url = match asset_web_url(uri) {
        Some(Ok(url)) => Ok(url),
        Some(Err(err)) => Err(format!("rejected: {err}")),
        None => Err("not an asset:// URI".to_string()),
    };
    PolicyProbe { stripped, web_url }
}

/// Generates a minimal deterministic uncompressed RGB PNG (`width x height`) with a diagonal color
/// gradient and crisp corner marker so Skia decoding produces unmistakable non-uniform pixels.
pub fn encode_pattern_png(width: u32, height: u32, primary: [u8; 3], accent: [u8; 3]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(((width * 3 + 1) * height) as usize);
    for y in 0..height {
        raw.push(0); // filter type: None
        for x in 0..width {
            let border = x < 4 || y < 4 || x + 4 >= width || y + 4 >= height;
            let checker = ((x / 12) + (y / 12)) % 2 == 0;
            let rgb = if border {
                accent
            } else if checker {
                primary
            } else {
                [
                    primary[0].saturating_add(accent[0] / 3),
                    primary[1].saturating_add(accent[1] / 3),
                    primary[2].saturating_add(accent[2] / 3),
                ]
            };
            raw.extend_from_slice(&rgb);
        }
    }

    let mut out = Vec::with_capacity(raw.len() + 128);
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB
    push_png_chunk(&mut out, *b"IHDR", &ihdr);

    let zlib = zlib_store_uncompressed(&raw);
    push_png_chunk(&mut out, *b"IDAT", &zlib);
    push_png_chunk(&mut out, *b"IEND", &[]);
    out
}

fn push_png_chunk(out: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(&kind);
    out.extend_from_slice(data);
    let crc = crc32(&kind, data);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn zlib_store_uncompressed(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    out.push(0x78);
    out.push(0x01);
    let mut offset = 0usize;
    while offset < data.len() {
        let chunk_len = (data.len() - offset).min(65535);
        let is_last = offset + chunk_len == data.len();
        out.push(u8::from(is_last));
        let len_u16 = chunk_len as u16;
        out.extend_from_slice(&len_u16.to_le_bytes());
        out.extend_from_slice(&(!len_u16).to_le_bytes());
        out.extend_from_slice(&data[offset..offset + chunk_len]);
        offset += chunk_len;
    }
    let adler = adler32(data);
    out.extend_from_slice(&adler.to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + u32::from(byte)) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

fn crc32(kind: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in kind.iter().chain(data.iter()) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_and_rejected_presets_match_portable_policy() {
        let ocean = evaluate_uri(PRESETS[0].uri);
        assert_eq!(ocean.stripped.as_deref(), Some("badges/ocean.png"));
        assert_eq!(ocean.web_url.as_deref(), Ok("assets/badges/ocean.png"));

        let space = evaluate_uri(PRESETS[1].uri);
        assert_eq!(space.web_url.as_deref(), Ok("assets/badges/amber%20tile.png"));

        for rejected in &PRESETS[3..] {
            let probe = evaluate_uri(rejected.uri);
            assert!(
                probe.web_url.is_err(),
                "expected {} to be rejected, got {:?}",
                rejected.uri,
                probe.web_url
            );
        }
    }
}

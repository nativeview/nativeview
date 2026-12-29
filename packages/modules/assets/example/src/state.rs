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
    /// Short explanation of the policy rule demonstrated.
    pub note: &'static str,
}

/// Built-in presets covering valid bundled assets, percent-encoding, and rejected traversal/NUL paths.
pub const PRESETS: &[AssetPreset] = &[
    AssetPreset {
        id: "ocean",
        label: "Ocean PNG",
        uri: "asset://badges/ocean.png",
        note: "Valid bundled PNG resolved via BundleAssetSource / assets/badges/ocean.png",
    },
    AssetPreset {
        id: "amber-space",
        label: "Amber Tile (Space)",
        uri: "asset://badges/amber tile.png",
        note: "Spaces percent-encode cleanly to assets/badges/amber%20tile.png",
    },
    AssetPreset {
        id: "manifest",
        label: "Manifest Text",
        uri: "asset://manifest/info.txt",
        note: "Valid non-image text asset under bundle root",
    },
    AssetPreset {
        id: "traversal",
        label: "Reject: .. Traversal",
        uri: "asset://../secret.txt",
        note: "Parent-segment traversal is rejected identically on every platform",
    },
    AssetPreset {
        id: "backslash",
        label: "Reject: Backslash",
        uri: "asset://badges\\win.png",
        note: "Windows-style backslashes are rejected by the portable asset policy",
    },
    AssetPreset {
        id: "nul",
        label: "Reject: Embedded NUL",
        uri: "asset://badges/bad%00null.png",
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

/// Generates a minimal deterministic RGB PNG (`width x height`) with a checkerboard fill and
/// crisp corner border so Skia decoding produces unmistakable non-uniform pixels.
pub fn encode_pattern_png(width: u32, height: u32, primary: [u8; 3], accent: [u8; 3]) -> Vec<u8> {
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            let border = x < 4 || y < 4 || x + 4 >= width || y + 4 >= height;
            let checker = ((x / 12) + (y / 12)) % 2 == 0;
            let pixel = if border {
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
            rgb.extend_from_slice(&pixel);
        }
    }
    nativeview_image::encode_rgb_png(width, height, &rgb).unwrap_or_default()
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

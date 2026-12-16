//! JSON file format for the web packer's asset manifest.

use nativeview_web_delivery::manifest::AssetManifest;

/// Serializes the asset manifest with a trailing newline for the output file.
pub fn encode_asset_manifest(manifest: &AssetManifest) -> Result<String, serde_json::Error> {
    let mut json = serde_json::to_string_pretty(manifest)?;
    json.push('\n');
    Ok(json)
}

/// Parses an asset manifest previously written by the packer.
pub fn decode_asset_manifest(raw: &str) -> Result<AssetManifest, serde_json::Error> {
    serde_json::from_str(raw)
}

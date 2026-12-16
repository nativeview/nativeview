//! Modifier `bplist00` attachment builders and `LNAction` sentinel substitution helpers.

use crate::archive::FileArchiveReader;
use crate::bplist::{decode_bplist, encode_bplist, PlistValue};
use crate::error::ChronoError;

/// Placeholder sentinel baked into the `.appex` dummy `NvChronoActionIntent(actionId:payload:)`
/// so Rust can clone Apple's runtime-valid `LNAction` template and substitute real per-button IDs.
pub const LN_ACTION_ID_SENTINEL: &str = "__NV_ACTION_ID__";
/// Placeholder sentinel for `NvChronoActionIntent.payload`.
pub const LN_ACTION_PAYLOAD_SENTINEL: &str = "__NV_PAYLOAD__";

/// Builds the 1-element `bplist00` chunk for `WidgetKit.WidgetContentLayerTag`.
pub fn encode_content_layer_tag_chunk(
    layer: u64,
    identity: u32,
    w: f32,
    h: f32,
) -> Result<Vec<u8>, ChronoError> {
    let plist = PlistValue::Array(vec![PlistValue::Dict(vec![
        (
            "modifier".into(),
            PlistValue::Dict(vec![("contentLayer".into(), PlistValue::UInt(layer))]),
        ),
        (
            "identity".into(),
            PlistValue::Dict(vec![("value".into(), PlistValue::UInt(u64::from(identity)))]),
        ),
        (
            "size".into(),
            PlistValue::Array(vec![PlistValue::Real(f64::from(w)), PlistValue::Real(f64::from(h))]),
        ),
    ])]);
    encode_bplist(&plist)
}

/// Builds the 1-element `bplist00` chunk for `SwiftUI.ArchivableLinkModifier`.
pub fn encode_archivable_link_chunk(
    url: &str,
    is_sensitive: bool,
    identity: u32,
    w: f32,
    h: f32,
) -> Result<Vec<u8>, ChronoError> {
    let plist = PlistValue::Array(vec![PlistValue::Dict(vec![
        (
            "modifier".into(),
            PlistValue::Dict(vec![(
                "configuration".into(),
                PlistValue::Dict(vec![
                    (
                        "url".into(),
                        PlistValue::Dict(vec![("relative".into(), PlistValue::String(url.into()))]),
                    ),
                    ("isSensitive".into(), PlistValue::Bool(is_sensitive)),
                ]),
            )]),
        ),
        (
            "identity".into(),
            PlistValue::Dict(vec![("value".into(), PlistValue::UInt(u64::from(identity)))]),
        ),
        (
            "size".into(),
            PlistValue::Array(vec![PlistValue::Real(f64::from(w)), PlistValue::Real(f64::from(h))]),
        ),
    ])]);
    encode_bplist(&plist)
}

/// Builds the 1-element `bplist00` chunk for `WidgetKit.WidgetURLModifier`.
pub fn encode_widget_url_chunk(
    url: Option<&str>,
    identity: u32,
    w: f32,
    h: f32,
) -> Result<Vec<u8>, ChronoError> {
    let mut mod_dict = Vec::new();
    if let Some(u) = url {
        mod_dict.push((
            "url".into(),
            PlistValue::Dict(vec![("relative".into(), PlistValue::String(u.into()))]),
        ));
    }
    let plist = PlistValue::Array(vec![PlistValue::Dict(vec![
        ("modifier".into(), PlistValue::Dict(mod_dict)),
        (
            "identity".into(),
            PlistValue::Dict(vec![("value".into(), PlistValue::UInt(u64::from(identity)))]),
        ),
        (
            "size".into(),
            PlistValue::Array(vec![PlistValue::Real(f64::from(w)), PlistValue::Real(f64::from(h))]),
        ),
    ])]);
    encode_bplist(&plist)
}

/// Builds the 1-element `bplist00` chunk for `SwiftUI.ArchivableButtonAppIntentModifier`.
///
/// `ln_action_bytes` is the `NSKeyedArchiver` `bplist00` payload of `LNAction`.
pub fn encode_archivable_button_intent_chunk(
    ln_action_bytes: &[u8],
    identity: u32,
    w: f32,
    h: f32,
) -> Result<Vec<u8>, ChronoError> {
    let plist = PlistValue::Array(vec![PlistValue::Dict(vec![
        (
            "modifier".into(),
            PlistValue::Dict(vec![
                (
                    "action".into(),
                    PlistValue::Dict(vec![(
                        "lnAction".into(),
                        PlistValue::Data(ln_action_bytes.to_vec()),
                    )]),
                ),
                ("isEnabled".into(), PlistValue::Bool(true)),
            ]),
        ),
        (
            "identity".into(),
            PlistValue::Dict(vec![("value".into(), PlistValue::UInt(u64::from(identity)))]),
        ),
        (
            "size".into(),
            PlistValue::Array(vec![PlistValue::Real(f64::from(w)), PlistValue::Real(f64::from(h))]),
        ),
    ])]);
    encode_bplist(&plist)
}

/// Builds the 1-element `bplist00` chunk for `SwiftUI.ArchivableToggleAppIntentModifier`.
pub fn encode_archivable_toggle_intent_chunk(
    is_on: bool,
    ln_action_bytes: &[u8],
    identity: u32,
    w: f32,
    h: f32,
) -> Result<Vec<u8>, ChronoError> {
    let plist = PlistValue::Array(vec![PlistValue::Dict(vec![
        (
            "modifier".into(),
            PlistValue::Dict(vec![
                (
                    "toggleState".into(),
                    PlistValue::Dict(vec![
                        ("value".into(), PlistValue::UInt(u64::from(is_on))),
                        (
                            "appIntentAction".into(),
                            PlistValue::Dict(vec![(
                                "lnAction".into(),
                                PlistValue::Data(ln_action_bytes.to_vec()),
                            )]),
                        ),
                    ]),
                ),
                ("isEnabled".into(), PlistValue::Bool(true)),
            ]),
        ),
        (
            "identity".into(),
            PlistValue::Dict(vec![("value".into(), PlistValue::UInt(u64::from(identity)))]),
        ),
        (
            "size".into(),
            PlistValue::Array(vec![PlistValue::Real(f64::from(w)), PlistValue::Real(f64::from(h))]),
        ),
    ])]);
    encode_bplist(&plist)
}

pub(crate) fn extract_ln_action_template(reader: &FileArchiveReader<'_>) -> Option<Vec<u8>> {
    for i in 0..reader.len() {
        let chunk = reader.chunk(i)?;
        if !chunk.starts_with(b"bplist00") {
            continue;
        }
        let Ok(PlistValue::Array(arr)) = decode_bplist(chunk) else {
            continue;
        };
        let Some(first) = arr.first() else {
            continue;
        };
        if let Some(PlistValue::Data(ln_bytes)) = first
            .get("modifier")
            .and_then(|m| m.get("action"))
            .and_then(|a| a.get("lnAction"))
        {
            return Some(ln_bytes.clone());
        }
    }
    None
}

pub(crate) fn patch_plist_sentinels(val: &mut PlistValue, action_id: &str, payload: &str) {
    match val {
        PlistValue::String(s) => {
            if s == LN_ACTION_ID_SENTINEL {
                *s = action_id.to_owned();
            } else if s == LN_ACTION_PAYLOAD_SENTINEL {
                *s = payload.to_owned();
            } else if s.contains(LN_ACTION_ID_SENTINEL) || s.contains(LN_ACTION_PAYLOAD_SENTINEL) {
                // Single-pass replacement so a sentinel appearing inside `action_id` is never re-substituted.
                let mut out = String::with_capacity(s.len());
                let mut rest = s.as_str();
                while !rest.is_empty() {
                    let id_pos = rest.find(LN_ACTION_ID_SENTINEL);
                    let pay_pos = rest.find(LN_ACTION_PAYLOAD_SENTINEL);
                    match (id_pos, pay_pos) {
                        (Some(i), Some(p)) if i <= p => {
                            out.push_str(&rest[..i]);
                            out.push_str(action_id);
                            rest = &rest[i + LN_ACTION_ID_SENTINEL.len()..];
                        }
                        (Some(_), Some(p)) => {
                            out.push_str(&rest[..p]);
                            out.push_str(payload);
                            rest = &rest[p + LN_ACTION_PAYLOAD_SENTINEL.len()..];
                        }
                        (Some(i), None) => {
                            out.push_str(&rest[..i]);
                            out.push_str(action_id);
                            rest = &rest[i + LN_ACTION_ID_SENTINEL.len()..];
                        }
                        (None, Some(p)) => {
                            out.push_str(&rest[..p]);
                            out.push_str(payload);
                            rest = &rest[p + LN_ACTION_PAYLOAD_SENTINEL.len()..];
                        }
                        (None, None) => {
                            out.push_str(rest);
                            break;
                        }
                    }
                }
                *s = out;
            }
        }
        PlistValue::Data(bytes) if bytes.starts_with(b"bplist00") => {
            if let Ok(mut nested) = decode_bplist(bytes) {
                patch_plist_sentinels(&mut nested, action_id, payload);
                if let Ok(reencoded) = encode_bplist(&nested) {
                    *bytes = reencoded;
                }
            }
        }
        PlistValue::Array(items) => {
            for item in items {
                patch_plist_sentinels(item, action_id, payload);
            }
        }
        PlistValue::Dict(entries) => {
            for (_, v) in entries {
                patch_plist_sentinels(v, action_id, payload);
            }
        }
        _ => {}
    }
}

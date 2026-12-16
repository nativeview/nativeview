//! `.chrono-timeline` manifest (`WidgetArchivableMetadata`), `ArchivedViewCore.Metadata` JSON,
//! `_DisplayList_StableIdentityMap`, Cartesian environment slot enumeration, and modifier `bplist00`
//! attachment builders.

pub mod json;
pub mod modifiers;

use nativeview_hash::xxh64;

use crate::archive::{FileArchiveReader, FileArchiveWriter};
use crate::bplist::{decode_bplist, encode_bplist, PlistValue};
use crate::error::ChronoError;
use crate::proto::{ProtoField, ProtoReader, ProtoWriter};

pub use json::{ArchiveJsonMetadata, IOS27_ARCHIVE_MAJOR_VERSION};
pub use modifiers::{
    encode_archivable_button_intent_chunk, encode_archivable_link_chunk,
    encode_archivable_toggle_intent_chunk, encode_content_layer_tag_chunk, encode_widget_url_chunk,
    LN_ACTION_ID_SENTINEL, LN_ACTION_PAYLOAD_SENTINEL,
};

use modifiers::{extract_ln_action_template, patch_plist_sentinels};

/// One entry in `_DisplayList_StableIdentityMap` (`stableIDsAttachment`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StableIdentityEntry {
    pub identity: u32,
    pub hash20: [u8; 20],
    pub serial: u32,
}

impl StableIdentityEntry {
    /// Derives a deterministic 20-byte hash from `(seed, node_key)` using `xxh64`.
    pub fn deterministic(identity: u32, seed: u64, serial: u32) -> Self {
        let h0 = xxh64(&identity.to_le_bytes(), seed);
        let h1 = xxh64(&serial.to_le_bytes(), h0 ^ 0x9E37_79B9_7F4A_7C15);
        let h2 = xxh64(&h1.to_le_bytes(), seed ^ 0xBF58_476D_1CE4_E5B9);
        let mut hash20 = [0u8; 20];
        hash20[0..8].copy_from_slice(&h0.to_le_bytes());
        hash20[8..16].copy_from_slice(&h1.to_le_bytes());
        hash20[16..20].copy_from_slice(&h2.to_le_bytes()[0..4]);
        Self { identity, hash20, serial }
    }
}

/// Encodes `_DisplayList_StableIdentityMap` Protobuf bytes.
pub fn encode_stable_identity_map(entries: &[StableIdentityEntry]) -> Vec<u8> {
    let mut w = ProtoWriter::with_capacity(entries.len() * 34);
    for entry in entries {
        w.write_message(1, |m| {
            m.write_varint(1, u64::from(entry.identity));
            m.write_message(2, |sid| {
                sid.write_message(1, |sh| {
                    sh.write_bytes(1, &entry.hash20);
                });
                sid.write_varint(2, u64::from(entry.serial));
            });
        });
    }
    w.into_bytes()
}

/// Decodes `_DisplayList_StableIdentityMap` Protobuf bytes.
pub fn decode_stable_identity_map(bytes: &[u8]) -> Result<Vec<StableIdentityEntry>, ChronoError> {
    let mut out = Vec::new();
    let mut r = ProtoReader::new(bytes);
    while let Some(field) = r.next_field()? {
        if let ProtoField::Bytes { field: 1, data } = field {
            let mut identity = 0u32;
            let mut hash20 = [0u8; 20];
            let mut serial = 0u32;
            let mut er = ProtoReader::new(data);
            while let Some(ef) = er.next_field()? {
                match ef {
                    ProtoField::Varint { field: 1, value } => identity = value as u32,
                    ProtoField::Bytes { field: 2, data: sid_data } => {
                        let mut sr = ProtoReader::new(sid_data);
                        while let Some(sf) = sr.next_field()? {
                            match sf {
                                ProtoField::Bytes { field: 1, data: sh_data } => {
                                    let mut hr = ProtoReader::new(sh_data);
                                    while let Some(hf) = hr.next_field()? {
                                        if let ProtoField::Bytes { field: 1, data: digest } = hf {
                                            let n = digest.len().min(20);
                                            hash20[..n].copy_from_slice(&digest[..n]);
                                        }
                                    }
                                }
                                ProtoField::Varint { field: 2, value } => serial = value as u32,
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            out.push(StableIdentityEntry { identity, hash20, serial });
        }
    }
    Ok(out)
}

/// Widget rendering mode from `WidgetArchivableMetadata.environment.widgetRenderScheme`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WidgetRenderMode {
    #[default]
    FullColor,
    Accented,
    Vibrant,
}

/// Resolved `(entry × environment)` permutation slot inside a `.chrono-timeline` archive.
#[derive(Debug, Clone, PartialEq)]
pub struct ArchiveStateSlot {
    /// Flat index into `stateAttachments` and `viewMetadata`.
    pub state_index: usize,
    /// Timeline entry index into `entryMetadata`.
    pub entry_index: usize,
    /// Entry effective date (Unix epoch seconds).
    pub entry_epoch_s: i64,
    /// Resolved color scheme (`true` = dark, `false` = light).
    pub is_dark: bool,
    /// Resolved widget render mode (`0` = fullColor, `1` = accented, `2` = vibrant).
    pub render_mode: WidgetRenderMode,
    /// Privacy redaction active (`redactionReasons != 0`).
    pub is_redacted: bool,
    /// Widget family integer (`1` = small, `2` = medium, `3` = large, etc.).
    pub widget_family: i64,
    /// Widget logical point size decoded from existing state or `widgetMetrics` OPACK.
    pub width: f32,
    pub height: f32,
    /// Display scale factor (`2.0` / `3.0`).
    pub scale: f32,
}

/// Parsed template extracted from an existing `.chrono-timeline` (such as `WidgetKit`'s `Color.clear`
/// staging archive) ready to splice new compiled `DisplayList` states into.
#[derive(Debug, Clone)]
pub struct ArchiveTemplate {
    pub json: ArchiveJsonMetadata,
    pub manifest: PlistValue,
    pub slots: Vec<ArchiveStateSlot>,
    /// Authentic `NSKeyedArchiver` `LNAction` template extracted from a dummy `Button(intent:)`
    /// chunk in the staging archive, if present.
    pub ln_action_template: Option<Vec<u8>>,
    /// Widget kind string decoded from `manifest["widget"]` (`CHSWidget`), if present.
    pub widget_kind: Option<String>,
}

const APPLE_EPOCH_UNIX_OFFSET_S: f64 = 978_307_200.0;

impl ArchiveTemplate {
    /// Parses a real `.chrono-timeline` archive into an [`ArchiveTemplate`], resolving its exact
    /// `(entry × environment)` Cartesian state slots and logical widget dimensions.
    pub fn from_archive_bytes(bytes: &[u8]) -> Result<Self, ChronoError> {
        let reader = FileArchiveReader::open(bytes)?;
        if reader.len() < 3 {
            return Err(ChronoError::Truncated("chrono-timeline must have at least 3 chunks"));
        }
        let json_bytes = reader
            .chunk(reader.len() - 1)
            .ok_or(ChronoError::Truncated("missing JSON metadata chunk"))?;
        let json = ArchiveJsonMetadata::parse_json_bytes(json_bytes)?;
        let manifest_bytes = reader
            .chunk(json.data_attachment as usize)
            .ok_or(ChronoError::Truncated("missing dataAttachment manifest chunk"))?;
        let manifest = decode_bplist(manifest_bytes)?;

        let mut fallback_size = (164.333_33_f32, 164.333_33_f32);
        if let Some(&first_state_idx) = json.state_attachments.first()
            && let Some(state_bytes) = reader.chunk(first_state_idx as usize)
            && let Some((w, h)) = peek_state_size(state_bytes)
        {
            fallback_size = (w, h);
        }

        let ln_action_template = extract_ln_action_template(&reader);
        let widget_kind = extract_widget_kind_from_manifest(&manifest);
        let slots = enumerate_state_slots(&manifest, &json, &reader, fallback_size);
        Ok(Self { json, manifest, slots, ln_action_template, widget_kind })
    }

    /// Instantiates a real `NSKeyedArchiver` `LNAction` payload for `(action_id, payload)` by
    /// cloning the staging archive's authentic `LNAction` template and replacing sentinel strings.
    pub fn instantiate_ln_action(
        &self,
        action_id: &str,
        payload: &str,
    ) -> Result<Option<Vec<u8>>, ChronoError> {
        let Some(ref template_bytes) = self.ln_action_template else {
            return Ok(None);
        };
        let mut plist = decode_bplist(template_bytes)?;
        patch_plist_sentinels(&mut plist, action_id, payload);
        Ok(Some(encode_bplist(&plist)?))
    }

    /// Rebuilds a complete `0xD1561A71` archive by keeping Apple's exact manifest (`CHSWidget`,
    /// `widgetMetrics`, `extensionBundle`, `systemVersion`, `environment`) and splicing in new
    /// state attachment indices, stable identity entries, and optional per-state widget URLs.
    pub fn finalize_into(
        &self,
        writer: &mut FileArchiveWriter,
        state_attachments: Vec<u32>,
        stable_ids: &[StableIdentityEntry],
        state_urls: &[Option<&str>],
    ) -> Result<Vec<u8>, ChronoError> {
        let stable_bytes = encode_stable_identity_map(stable_ids);
        let stable_idx = writer.push_raw(stable_bytes);

        let patched_manifest =
            patch_manifest_view_urls(&self.manifest, state_attachments.len(), state_urls);
        let manifest_bytes = encode_bplist(&patched_manifest)?;
        let data_idx = writer.push_raw(manifest_bytes);

        let mut out_json = self.json.clone();
        out_json.stable_ids_attachment = stable_idx;
        out_json.data_attachment = data_idx;
        out_json.state_attachments = state_attachments;
        let _json_idx = writer.push_raw(out_json.to_json_bytes());

        Ok(writer.finish())
    }
}

fn extract_widget_kind_from_manifest(manifest: &PlistValue) -> Option<String> {
    let PlistValue::Data(widget_bytes) = manifest.get("widget")? else {
        return None;
    };
    let root = decode_bplist(widget_bytes).ok()?;
    let PlistValue::Array(objs) = root.get("$objects")? else {
        return None;
    };
    let root_uid = root
        .get("$top")
        .and_then(|t| t.get("root"))
        .and_then(|u| match *u {
            PlistValue::Uid(v) => Some(v as usize),
            _ => None,
        })?;
    let widget_dict = objs.get(root_uid)?;
    let kind_val = widget_dict.get("kind")?;
    match kind_val {
        PlistValue::String(s) if !s.is_empty() => Some(s.clone()),
        PlistValue::Uid(idx) => objs.get(*idx as usize)?.as_str().map(str::to_owned),
        _ => None,
    }
}

fn peek_state_size(state_bytes: &[u8]) -> Option<(f32, f32)> {
    let mut r = ProtoReader::new(state_bytes);
    while let Ok(Some(f)) = r.next_field() {
        if let ProtoField::Bytes { field: 1, data } = f {
            let mut w = 0.0f32;
            let mut h = 0.0f32;
            let mut sr = ProtoReader::new(data);
            while let Ok(Some(sf)) = sr.next_field() {
                match sf.field() {
                    1 => w = sf.as_f32().unwrap_or(0.0),
                    2 => h = sf.as_f32().unwrap_or(0.0),
                    _ => {}
                }
            }
            if w > 0.0 && h > 0.0 {
                return Some((w, h));
            }
        }
    }
    None
}

fn enumerate_state_slots(
    manifest: &PlistValue,
    json: &ArchiveJsonMetadata,
    reader: &FileArchiveReader<'_>,
    fallback_size: (f32, f32),
) -> Vec<ArchiveStateSlot> {
    let entry_epochs: Vec<i64> = match manifest.get("entryMetadata") {
        Some(PlistValue::Array(entries)) if !entries.is_empty() => entries
            .iter()
            .map(|e| match e.get("date") {
                Some(PlistValue::Date(d)) => (*d + APPLE_EPOCH_UNIX_OFFSET_S) as i64,
                _ => 0,
            })
            .collect(),
        _ => vec![0],
    };

    // Sort environment keys alphabetically (matching WidgetKit.WidgetEnvironment._sortedValuesCache).
    let mut env_axes: Vec<(&str, &[PlistValue])> = Vec::new();
    if let Some(PlistValue::Dict(env_dict)) = manifest.get("environment") {
        for (k, v) in env_dict {
            if let PlistValue::Array(arr) = v
                && !arr.is_empty()
            {
                env_axes.push((k.as_str(), arr.as_slice()));
            }
        }
    }
    env_axes.sort_by(|a, b| a.0.cmp(b.0));

    let env_count: usize = env_axes.iter().map(|(_, a)| a.len()).product::<usize>().max(1);
    let total_states = json.state_attachments.len().max(entry_epochs.len() * env_count);

    let mut slots = Vec::with_capacity(total_states);
    for state_index in 0..total_states {
        let entry_index = (state_index / env_count).min(entry_epochs.len().saturating_sub(1));
        let mut env_rem = state_index % env_count;
        let mut is_dark = false;
        let mut render_mode = WidgetRenderMode::FullColor;
        let mut is_redacted = false;
        let mut widget_family = 1i64;
        let mut scale = 3.0f32;

        // Innermost axis varies fastest (rightmost in alphabetically sorted env_axes).
        let mut stride = env_count;
        for (key, values) in &env_axes {
            stride /= values.len();
            let idx = (env_rem / stride).min(values.len() - 1);
            env_rem %= stride;
            let val = &values[idx];
            match *key {
                "colorScheme" => is_dark = val.as_str() == Some("dark"),
                "widgetRenderScheme" => {
                    if let Some(mode) = val
                        .get("renderingMode")
                        .and_then(|m| m.get("mode"))
                        .and_then(PlistValue::as_i64)
                    {
                        render_mode = match mode {
                            1 => WidgetRenderMode::Accented,
                            2 => WidgetRenderMode::Vibrant,
                            _ => WidgetRenderMode::FullColor,
                        };
                    }
                }
                "redactionReasons" => is_redacted = val.as_i64().unwrap_or(0) != 0,
                "widgetFamily" => widget_family = val.as_i64().unwrap_or(1),
                "_widgetDisplayProperties" => {
                    if let Some(PlistValue::Real(s)) = val.get("scale")
                        && *s > 0.0
                    {
                        scale = *s as f32;
                    }
                }
                _ => {}
            }
        }

        let (width, height) = json
            .state_attachments
            .get(state_index)
            .and_then(|&att| reader.chunk(att as usize))
            .and_then(peek_state_size)
            .unwrap_or(fallback_size);

        slots.push(ArchiveStateSlot {
            state_index,
            entry_index,
            entry_epoch_s: entry_epochs[entry_index],
            is_dark,
            render_mode,
            is_redacted,
            widget_family,
            width,
            height,
            scale,
        });
    }
    slots
}

fn patch_manifest_view_urls(
    manifest: &PlistValue,
    state_count: usize,
    state_urls: &[Option<&str>],
) -> PlistValue {
    let PlistValue::Dict(entries) = manifest else {
        return manifest.clone();
    };
    let mut patched = Vec::with_capacity(entries.len());
    for (k, v) in entries {
        if k == "viewMetadata" {
            let existing = match v {
                PlistValue::Array(arr) => arr.as_slice(),
                _ => &[],
            };
            let mut next_vm = Vec::with_capacity(state_count);
            for i in 0..state_count {
                let mut dict = match existing.get(i).or_else(|| existing.first()) {
                    Some(PlistValue::Dict(d)) => d.clone(),
                    _ => vec![
                        ("supportsForeground".into(), PlistValue::Bool(false)),
                        ("containsPrivacyRedactions".into(), PlistValue::Bool(false)),
                        ("containsInteractiveControls".into(), PlistValue::Bool(false)),
                    ],
                };
                if let Some(Some(url)) = state_urls.get(i) {
                    dict.retain(|(dk, _)| dk != "url");
                    dict.push((
                        "url".into(),
                        PlistValue::Dict(vec![("relative".into(), PlistValue::String((*url).into()))]),
                    ));
                }
                next_vm.push(PlistValue::Dict(dict));
            }
            patched.push((k.clone(), PlistValue::Array(next_vm)));
        } else {
            patched.push((k.clone(), v.clone()));
        }
    }
    PlistValue::Dict(patched)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_json_and_stable_ids() -> Result<(), ChronoError> {
        let meta = ArchiveJsonMetadata {
            archive_id: "8BF38D15-CCB2-4E29-BF92-079129EB443B".into(),
            data_attachment: 9,
            stable_ids_attachment: 8,
            state_attachments: vec![5, 7],
            ..ArchiveJsonMetadata::default()
        };
        let encoded = meta.to_json_bytes();
        let decoded = ArchiveJsonMetadata::parse_json_bytes(&encoded)?;
        assert_eq!(decoded, meta);

        let ids = vec![
            StableIdentityEntry::deterministic(136, 1, 1),
            StableIdentityEntry::deterministic(137, 2, 2),
        ];
        let id_bytes = encode_stable_identity_map(&ids);
        let decoded_ids = decode_stable_identity_map(&id_bytes)?;
        assert_eq!(decoded_ids, ids);
        Ok(())
    }

    #[test]
    fn parse_real_simulator_chrono_timeline_if_present() -> Result<(), ChronoError> {
        let Some(home) = std::env::var_os("HOME") else {
            return Ok(());
        };
        let devices_root =
            std::path::PathBuf::from(home).join("Library/Developer/CoreSimulator/Devices");
        if !devices_root.is_dir() {
            return Ok(());
        }
        let mut checked = 0usize;
        if let Ok(devices) = std::fs::read_dir(&devices_root) {
            'outer: for dev in devices.flatten() {
                let sim_root = dev.path().join("data/Containers/Data/PluginKitPlugin");
                if !sim_root.is_dir() {
                    continue;
                }
                if let Ok(plugins) = std::fs::read_dir(&sim_root) {
                    for plugin in plugins.flatten() {
                        let timelines = plugin.path().join("SystemData/com.apple.chrono/timelines");
                        if !timelines.is_dir() {
                            continue;
                        }
                        if let Ok(kinds) = std::fs::read_dir(&timelines) {
                            for kind in kinds.flatten() {
                                if let Ok(files) = std::fs::read_dir(kind.path()) {
                                    for file in files.flatten() {
                                        let p = file.path();
                                        if p.extension().and_then(|e| e.to_str())
                                            != Some("chrono-timeline")
                                        {
                                            continue;
                                        }
                                        let bytes = std::fs::read(&p)
                                            .map_err(|_| ChronoError::InvalidInput("read"))?;
                                        let tpl = ArchiveTemplate::from_archive_bytes(&bytes)?;
                                        assert_eq!(
                                            tpl.json.major_version,
                                            IOS27_ARCHIVE_MAJOR_VERSION
                                        );
                                        assert_eq!(tpl.slots.len(), tpl.json.state_attachments.len());
                                        assert!(!tpl.slots.is_empty());
                                        checked += 1;
                                        if checked >= 5 {
                                            break 'outer;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        let _ = checked;
        Ok(())
    }
}

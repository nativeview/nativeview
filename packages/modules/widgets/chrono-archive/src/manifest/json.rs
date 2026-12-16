//! Tail JSON (`ArchivedViewCore.Metadata`, chunk `count - 1`) parser and serializer without
//! `serde_json`.

use crate::error::ChronoError;

/// Verified iOS 27 `ArchivedViewCore.Metadata.majorVersion`.
pub const IOS27_ARCHIVE_MAJOR_VERSION: u32 = 13;

/// Parsed tail JSON (`ArchivedViewCore.Metadata`, chunk `count - 1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveJsonMetadata {
    pub archive_id: String,
    pub data_attachment: u32,
    pub deployment_version: u32,
    pub encoding_style: u32,
    pub linked_on_version: u32,
    pub major_version: u32,
    pub preferred_bundle_language: String,
    pub preferred_composition_language: u32,
    pub stable_ids_attachment: u32,
    pub state_attachments: Vec<u32>,
}

impl Default for ArchiveJsonMetadata {
    fn default() -> Self {
        Self {
            archive_id: "00000000-0000-4000-8000-000000000001".into(),
            data_attachment: 0,
            deployment_version: 5,
            encoding_style: 0,
            linked_on_version: 5,
            major_version: IOS27_ARCHIVE_MAJOR_VERSION,
            preferred_bundle_language: "en".into(),
            preferred_composition_language: 1,
            stable_ids_attachment: 0,
            state_attachments: Vec::new(),
        }
    }
}

impl ArchiveJsonMetadata {
    /// Serializes to compact canonical JSON (zero `serde_json` dependency).
    pub fn to_json_bytes(&self) -> Vec<u8> {
        let mut s = String::with_capacity(256);
        s.push('{');
        push_json_str_field(&mut s, "archiveID", &self.archive_id, true);
        push_json_u32_field(&mut s, "dataAttachment", self.data_attachment, false);
        push_json_u32_field(&mut s, "deploymentVersion", self.deployment_version, false);
        push_json_u32_field(&mut s, "encodingStyle", self.encoding_style, false);
        s.push_str(",\"intelligenceContentAttachments\":[]");
        push_json_u32_field(&mut s, "linkedOnVersion", self.linked_on_version, false);
        push_json_u32_field(&mut s, "majorVersion", self.major_version, false);
        push_json_str_field(
            &mut s,
            "preferredBundleLanguage",
            &self.preferred_bundle_language,
            false,
        );
        push_json_u32_field(
            &mut s,
            "preferredCompositionLanguage",
            self.preferred_composition_language,
            false,
        );
        push_json_u32_field(&mut s, "stableIDsAttachment", self.stable_ids_attachment, false);
        s.push_str(",\"stateAttachments\":[");
        for (i, id) in self.state_attachments.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            s.push_str(&id.to_string());
        }
        s.push_str("]}");
        s.into_bytes()
    }

    /// Parses the flat `ArchivedViewCore.Metadata` JSON chunk without `serde_json`.
    pub fn parse_json_bytes(bytes: &[u8]) -> Result<Self, ChronoError> {
        let text = core::str::from_utf8(bytes)
            .map_err(|_| ChronoError::InvalidInput("metadata JSON is not UTF-8"))?
            .trim();
        if !text.starts_with('{') || !text.ends_with('}') {
            return Err(ChronoError::InvalidInput("metadata JSON must be an object"));
        }
        let data_attachment = extract_json_u32(text, "dataAttachment")
            .ok_or(ChronoError::InvalidInput("metadata JSON missing dataAttachment"))?;
        let major_version = extract_json_u32(text, "majorVersion")
            .ok_or(ChronoError::InvalidInput("metadata JSON missing majorVersion"))?;
        let mut out = Self { data_attachment, major_version, ..Self::default() };
        if let Some(v) = extract_json_string(text, "archiveID") {
            out.archive_id = v;
        }
        if let Some(v) = extract_json_u32(text, "deploymentVersion") {
            out.deployment_version = v;
        }
        if let Some(v) = extract_json_u32(text, "encodingStyle") {
            out.encoding_style = v;
        }
        if let Some(v) = extract_json_u32(text, "linkedOnVersion") {
            out.linked_on_version = v;
        }
        if let Some(v) = extract_json_string(text, "preferredBundleLanguage") {
            out.preferred_bundle_language = v;
        }
        if let Some(v) = extract_json_u32(text, "preferredCompositionLanguage") {
            out.preferred_composition_language = v;
        }
        if let Some(v) = extract_json_u32(text, "stableIDsAttachment") {
            out.stable_ids_attachment = v;
        }
        if let Some(arr) = extract_json_u32_array(text, "stateAttachments") {
            out.state_attachments = arr;
        }
        Ok(out)
    }
}

fn push_json_str_field(out: &mut String, key: &str, value: &str, first: bool) {
    if !first {
        out.push(',');
    }
    out.push('"');
    out.push_str(key);
    out.push_str("\":\"");
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_json_u32_field(out: &mut String, key: &str, value: u32, first: bool) {
    if !first {
        out.push(',');
    }
    out.push('"');
    out.push_str(key);
    out.push_str("\":");
    out.push_str(&value.to_string());
}

fn find_json_value_start<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let quoted = format!("\"{key}\"");
    let mut offset = 0usize;
    while let Some(pos) = text[offset..].find(&quoted) {
        let after_key = text[offset + pos + quoted.len()..].trim_start();
        if let Some(after_colon) = after_key.strip_prefix(':') {
            return Some(after_colon.trim_start());
        }
        offset += pos + quoted.len();
    }
    None
}

fn extract_json_string(text: &str, key: &str) -> Option<String> {
    let rest = find_json_value_start(text, key)?;
    let inner = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut escaped = false;
    for ch in inner.chars() {
        if escaped {
            match ch {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                other => out.push(other),
            }
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn extract_json_u32(text: &str, key: &str) -> Option<u32> {
    let rest = find_json_value_start(text, key)?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn extract_json_u32_array(text: &str, key: &str) -> Option<Vec<u32>> {
    let rest = find_json_value_start(text, key)?;
    let inner = rest.strip_prefix('[')?;
    let end = inner.find(']')?;
    let body = inner[..end].trim();
    if body.is_empty() {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    for part in body.split(',') {
        let trimmed = part.trim();
        if !trimmed.is_empty() {
            out.push(trimmed.parse().ok()?);
        }
    }
    Some(out)
}

//! Built-in wire-format decoder ([`default_tag_event_decoder`]) parsing standard tag
//! invalidation, wildcard `*`, `resync`, and `ping`/`keepalive` server push events.

use nativeview_rpc::Tag64;

use crate::types::Shared;

use super::{RealtimeDecoder, RealtimeDirective, RealtimeRawEvent};

/// Parses standard server-push events into [`RealtimeDirective`]s:
/// - `event == "ping"` or `"keepalive"` -> [`RealtimeDirective::Ignore`]
/// - `event == "resync"` -> [`RealtimeDirective::Resync`]
/// - `event == "invalidate"`:
///   - `"*"` (or any comma-separated token equal to `"*"`) -> [`RealtimeDirective::InvalidateAll`]
///   - comma-separated hexadecimal 64-bit [`Tag64`] values (optional `0x`/`0X` prefix) ->
///     [`RealtimeDirective::InvalidateTags`]
/// - all other events -> [`RealtimeDirective::Ignore`]
pub fn default_tag_event_decoder(raw: &RealtimeRawEvent) -> RealtimeDirective {
    match raw.event.as_str() {
        "ping" | "keepalive" => RealtimeDirective::Ignore,
        "resync" => RealtimeDirective::Resync,
        "invalidate" => parse_invalidate_data(&raw.data),
        _ => RealtimeDirective::Ignore,
    }
}

/// Returns [`default_tag_event_decoder`] wrapped as a [`RealtimeDecoder`].
pub fn default_tag_decoder() -> RealtimeDecoder {
    Shared::new(default_tag_event_decoder)
}

fn parse_invalidate_data(data: &str) -> RealtimeDirective {
    let trimmed = data.trim();
    if trimmed.is_empty() {
        return RealtimeDirective::Ignore;
    }
    if trimmed == "*" {
        return RealtimeDirective::InvalidateAll;
    }
    let mut tags = Vec::new();
    for token in trimmed.split(',') {
        let tok = token.trim();
        if tok.is_empty() {
            continue;
        }
        if tok == "*" {
            return RealtimeDirective::InvalidateAll;
        }
        let hex = tok
            .strip_prefix("0x")
            .or_else(|| tok.strip_prefix("0X"))
            .unwrap_or(tok);
        if let Ok(raw) = u64::from_str_radix(hex, 16) {
            let tag = Tag64::from_raw(raw);
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
    }
    if tags.is_empty() {
        RealtimeDirective::Ignore
    } else {
        RealtimeDirective::InvalidateTags(tags)
    }
}

//! Zero-allocation validation and control-character sanitization for Notifications v2.

use std::borrow::Cow;

use nativeview_abi::NvModStatus;

use crate::contract::{
    MAX_NOTIFICATION_ACTION_ID_BYTES, MAX_NOTIFICATION_ACTION_LABEL_BYTES,
    MAX_NOTIFICATION_ACTIONS, MAX_NOTIFICATION_ATTACHMENT_URI_BYTES, MAX_NOTIFICATION_ATTACHMENTS,
    MAX_NOTIFICATION_BODY_BYTES, MAX_NOTIFICATION_CHANNEL_DESC_BYTES,
    MAX_NOTIFICATION_CHANNEL_ID_BYTES, MAX_NOTIFICATION_CHANNEL_NAME_BYTES,
    MAX_NOTIFICATION_DATA_ENTRIES, MAX_NOTIFICATION_DATA_KEY_BYTES,
    MAX_NOTIFICATION_DATA_VALUE_BYTES, MAX_NOTIFICATION_ID_BYTES,
    MAX_NOTIFICATION_LIVE_COMPACT_LABEL_BYTES, MAX_NOTIFICATION_LIVE_MILESTONES,
    MAX_NOTIFICATION_LIVE_SEGMENTS, MAX_NOTIFICATION_LIVE_STATE_BYTES,
    MAX_NOTIFICATION_MIME_TYPE_BYTES, MAX_NOTIFICATION_PUSH_TOKEN_BYTES,
    MAX_NOTIFICATION_REPLY_BYTES, MAX_NOTIFICATION_SUBTITLE_BYTES, MAX_NOTIFICATION_TAG_BYTES,
    MAX_NOTIFICATION_TITLE_BYTES, MAX_NOTIFICATION_URL_BYTES,
};
use crate::spec::{
    LiveNotification, NotificationAction, NotificationActionKind, NotificationAttachment,
    NotificationChannelSpec, NotificationDataEntry, NotificationRequest, NotificationTrigger,
    NotificationTriggerKind, PushMessageRecord, PushRegisterConfig,
};

#[inline]
const fn is_ascii_control(b: u8) -> bool {
    b < 0x20 || b == 0x7F
}

#[inline]
const fn is_body_disallowed_control(b: u8) -> bool {
    (b < 0x20 && b != b'\n' && b != b'\t') || b == 0x7F
}

#[inline]
const fn is_id_byte_disallowed(b: u8) -> bool {
    b <= 0x20 || b == 0x7F
}

/// Returns `true` for Unicode C1 controls (`U+0080..=U+009F`), Bidi overrides/isolates/marks
/// (`U+061C`, `U+200E..=U+200F`, `U+202A..=U+202E`, `U+2066..=U+2069`), and Unicode line/paragraph
/// separators (`U+2028..=U+2029`).
#[inline]
const fn is_unicode_disallowed_control_or_bidi(ch: char) -> bool {
    matches!(
        ch,
        '\u{0080}'..='\u{009F}'
            | '\u{061C}'
            | '\u{200E}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// Returns `true` for zero-width and invisible formatting characters that carry no visible glyph.
#[inline]
const fn is_zero_width_or_invisible_format(ch: char) -> bool {
    matches!(
        ch,
        '\u{00AD}' | '\u{034F}' | '\u{180E}' | '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}'
    )
}

#[inline]
pub(crate) fn has_visible_content(s: &str) -> bool {
    if s.is_ascii() {
        return s.bytes().any(|b| !is_ascii_control(b) && b != b' ');
    }
    s.chars().any(|ch| {
        !ch.is_control()
            && !ch.is_whitespace()
            && !is_unicode_disallowed_control_or_bidi(ch)
            && !is_zero_width_or_invisible_format(ch)
    })
}

/// Strips ASCII control characters, Unicode C1 controls (`U+0080..=U+009F`), Bidi
/// overrides/isolates/marks, and `U+2028`/`U+2029` from single-line notification text
/// (`title`, `subtitle`, action labels, channel names).
///
/// Zero-allocation fast path: returns [`Cow::Borrowed`] whenever `input` contains no disallowed
/// characters (single byte scan for ASCII inputs).
#[inline]
pub fn sanitize_single_line(input: &str) -> Cow<'_, str> {
    if input.is_ascii() {
        if !input.bytes().any(is_ascii_control) {
            return Cow::Borrowed(input);
        }
        let mut out = String::with_capacity(input.len());
        for &b in input.as_bytes() {
            if !is_ascii_control(b) {
                out.push(b as char);
            }
        }
        return Cow::Owned(out);
    }
    if !input.chars().any(|ch| {
        (ch.is_ascii() && is_ascii_control(ch as u8)) || is_unicode_disallowed_control_or_bidi(ch)
    }) {
        return Cow::Borrowed(input);
    }
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if (ch.is_ascii() && is_ascii_control(ch as u8))
            || is_unicode_disallowed_control_or_bidi(ch)
        {
            continue;
        }
        out.push(ch);
    }
    Cow::Owned(out)
}

/// Strips disallowed ASCII control characters, Unicode C1 controls, Bidi overrides/isolates/marks,
/// and `U+2028`/`U+2029` from notification `body` or reply text while preserving `\n` and `\t`.
///
/// Zero-allocation fast path: returns [`Cow::Borrowed`] whenever `input` is already clean.
#[inline]
pub fn sanitize_body(input: &str) -> Cow<'_, str> {
    if input.is_ascii() {
        if !input.bytes().any(is_body_disallowed_control) {
            return Cow::Borrowed(input);
        }
        let mut out = String::with_capacity(input.len());
        for &b in input.as_bytes() {
            if !is_body_disallowed_control(b) {
                out.push(b as char);
            }
        }
        return Cow::Owned(out);
    }
    if !input.chars().any(|ch| {
        (ch.is_ascii() && is_body_disallowed_control(ch as u8))
            || is_unicode_disallowed_control_or_bidi(ch)
    }) {
        return Cow::Borrowed(input);
    }
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if (ch.is_ascii() && is_body_disallowed_control(ch as u8))
            || is_unicode_disallowed_control_or_bidi(ch)
        {
            continue;
        }
        out.push(ch);
    }
    Cow::Owned(out)
}

#[inline]
fn validate_identifier_bytes(value: &str, max_bytes: usize) -> Result<&str, NvModStatus> {
    if value.is_empty() || value.len() > max_bytes {
        return Err(NvModStatus::InvalidArg);
    }
    if value.is_ascii() {
        if value.bytes().any(is_id_byte_disallowed) {
            return Err(NvModStatus::InvalidArg);
        }
        return Ok(value);
    }
    if value.chars().any(|ch| {
        ch.is_control()
            || ch.is_whitespace()
            || is_unicode_disallowed_control_or_bidi(ch)
            || is_zero_width_or_invisible_format(ch)
    }) {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(value)
}

#[inline]
fn has_disallowed_uri_chars(value: &str) -> bool {
    if value.is_ascii() {
        return value.bytes().any(|b| b < 0x20 || b == 0x7F);
    }
    value.chars().any(|ch| {
        ch.is_control()
            || is_unicode_disallowed_control_or_bidi(ch)
            || is_zero_width_or_invisible_format(ch)
    })
}

/// Returns `true` if `scheme` (case-insensitive) is forbidden as a notification URL or attachment URI.
#[inline]
fn is_forbidden_uri_scheme(uri: &str) -> bool {
    let Some(colon) = uri.as_bytes().iter().position(|&b| b == b':') else {
        return false;
    };
    let scheme = &uri[..colon];
    scheme.eq_ignore_ascii_case("javascript")
        || scheme.eq_ignore_ascii_case("vbscript")
        || scheme.eq_ignore_ascii_case("data")
}

/// Returns `true` when `value` starts or ends with ASCII or Unicode whitespace (e.g. a
/// `" javascript:"` or `"\u{00A0}vbscript:"` prefix that would hide a forbidden scheme).
#[inline]
fn has_edge_whitespace(value: &str) -> bool {
    value.starts_with(char::is_whitespace) || value.ends_with(char::is_whitespace)
}

/// Shared URI policy for deep-link URLs, attachment URIs, and Service Worker paths: non-empty,
/// `<= max_bytes`, no control/Bidi/invisible characters, no leading/trailing whitespace, no
/// `javascript:`/`vbscript:`/`data:` scheme, and at least one visible character.
#[inline]
fn is_valid_uri(value: &str, max_bytes: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_bytes
        && !has_disallowed_uri_chars(value)
        && !has_edge_whitespace(value)
        && !is_forbidden_uri_scheme(value)
        && has_visible_content(value)
}

/// Returns the attachment target after an allowed `file://`, `asset://`, or `https://` prefix.
#[inline]
fn attachment_target(uri: &str) -> Option<&str> {
    ["file://", "asset://", "https://"]
        .into_iter()
        .find_map(|prefix| uri.strip_prefix(prefix))
}

/// Returns `true` when an attachment target names a real resource: `https://` needs a non-empty
/// host, `file://` / `asset://` need a non-empty path after leading slashes.
#[inline]
fn is_valid_attachment_target(uri: &str, target: &str) -> bool {
    if uri.starts_with("https://") {
        let host_end = target.find(['/', '?', '#']).unwrap_or(target.len());
        return has_visible_content(&target[..host_end]);
    }
    has_visible_content(target.trim_start_matches('/'))
}

/// Validates a notification identifier (`id`) with zero heap allocation on both success and failure.
#[inline]
pub fn validate_notification_id(id: &str) -> Result<&str, NvModStatus> {
    validate_identifier_bytes(id, MAX_NOTIFICATION_ID_BYTES)
}

/// Validates an optional grouping tag with zero heap allocation on both success and failure.
#[inline]
pub fn validate_notification_tag(tag: &str) -> Result<&str, NvModStatus> {
    validate_identifier_bytes(tag, MAX_NOTIFICATION_TAG_BYTES)
}

/// Validates a custom notification channel identifier with zero heap allocation.
#[inline]
pub fn validate_notification_channel_id(id: &str) -> Result<&str, NvModStatus> {
    validate_identifier_bytes(id, MAX_NOTIFICATION_CHANNEL_ID_BYTES)
}

/// Validates an action identifier with zero heap allocation.
#[inline]
pub fn validate_notification_action_id(id: &str) -> Result<&str, NvModStatus> {
    validate_identifier_bytes(id, MAX_NOTIFICATION_ACTION_ID_BYTES)
}

/// Validates raw UTF-8 bytes as a valid notification identifier (zero heap allocation).
#[inline]
pub fn validate_notification_id_utf8(bytes: &[u8]) -> Result<&str, NvModStatus> {
    let s = std::str::from_utf8(bytes).map_err(|_| NvModStatus::InvalidArg)?;
    validate_notification_id(s)
}

/// Validates a deep-link URL attached to a notification (zero heap allocation).
///
/// Accepts relative paths (`/...`) or explicit schemes (`myapp://...`, `https://...`) while
/// rejecting control/Bidi/NUL characters, leading/trailing whitespace, and
/// `javascript:`/`vbscript:`/`data:` schemes.
#[inline]
pub fn validate_notification_url(url: &str) -> Result<&str, NvModStatus> {
    if !is_valid_uri(url, MAX_NOTIFICATION_URL_BYTES) {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(url)
}

/// Validates a notification media attachment URI (`file://`, `asset://`, `https://` with a
/// non-empty host or path).
#[inline]
pub fn validate_notification_attachment(att: &NotificationAttachment) -> Result<(), NvModStatus> {
    if !is_valid_uri(&att.uri, MAX_NOTIFICATION_ATTACHMENT_URI_BYTES) {
        return Err(NvModStatus::InvalidArg);
    }
    match attachment_target(&att.uri) {
        Some(target) if is_valid_attachment_target(&att.uri, target) => {}
        _ => return Err(NvModStatus::InvalidArg),
    }
    if let Some(mime) = att.mime_type.as_deref()
        && (mime.is_empty()
            || mime.len() > MAX_NOTIFICATION_MIME_TYPE_BYTES
            || has_disallowed_uri_chars(mime)
            || !has_visible_content(mime))
    {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Validates a [`NotificationTrigger`] schedule with zero heap allocation.
#[inline]
pub fn validate_notification_trigger(trigger: &NotificationTrigger) -> Result<(), NvModStatus> {
    match trigger.kind {
        NotificationTriggerKind::Immediate => Ok(()),
        NotificationTriggerKind::DelaySeconds => {
            if trigger.value_i64 <= 0 {
                return Err(NvModStatus::InvalidArg);
            }
            // Apple `UNTimeIntervalNotificationTrigger` requires >= 60s when repeating.
            if trigger.repeats && trigger.value_i64 < 60 {
                return Err(NvModStatus::InvalidArg);
            }
            Ok(())
        }
        NotificationTriggerKind::UnixTimestampMs => {
            if trigger.value_i64 <= 0 || trigger.repeats {
                return Err(NvModStatus::InvalidArg);
            }
            Ok(())
        }
        NotificationTriggerKind::CalendarDaily => {
            if trigger.hour > 23 || trigger.minute > 59 {
                return Err(NvModStatus::InvalidArg);
            }
            Ok(())
        }
        NotificationTriggerKind::CalendarWeekly => {
            if trigger.hour > 23
                || trigger.minute > 59
                || trigger.weekday == 0
                || trigger.weekday > 7
            {
                return Err(NvModStatus::InvalidArg);
            }
            Ok(())
        }
    }
}

/// Validates a single [`NotificationAction`] with zero heap allocation.
#[inline]
pub fn validate_notification_action(action: &NotificationAction) -> Result<(), NvModStatus> {
    validate_notification_action_id(&action.id)?;
    if action.label.len() > MAX_NOTIFICATION_ACTION_LABEL_BYTES
        || action.label.as_bytes().contains(&0)
        || !has_visible_content(&action.label)
    {
        return Err(NvModStatus::InvalidArg);
    }
    if let Some(ph) = action.input_placeholder.as_deref()
        && (ph.len() > MAX_NOTIFICATION_ACTION_LABEL_BYTES || ph.as_bytes().contains(&0))
    {
        return Err(NvModStatus::InvalidArg);
    }
    if let Some(submit) = action.submit_label.as_deref()
        && (submit.len() > MAX_NOTIFICATION_ACTION_LABEL_BYTES || submit.as_bytes().contains(&0))
    {
        return Err(NvModStatus::InvalidArg);
    }
    if action.kind == NotificationActionKind::Button
        && (action.input_placeholder.is_some() || action.submit_label.is_some())
    {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Validates bounded metadata entries with zero heap allocation.
#[inline]
pub fn validate_notification_data(entries: &[NotificationDataEntry]) -> Result<(), NvModStatus> {
    if entries.len() > MAX_NOTIFICATION_DATA_ENTRIES {
        return Err(NvModStatus::InvalidArg);
    }
    for entry in entries {
        validate_identifier_bytes(&entry.key, MAX_NOTIFICATION_DATA_KEY_BYTES)?;
        if entry.value.len() > MAX_NOTIFICATION_DATA_VALUE_BYTES
            || entry.value.as_bytes().contains(&0)
        {
            return Err(NvModStatus::InvalidArg);
        }
    }
    Ok(())
}

/// Validates an inline reply text payload with zero heap allocation.
#[inline]
pub fn validate_notification_reply(reply: &str) -> Result<&str, NvModStatus> {
    if reply.len() > MAX_NOTIFICATION_REPLY_BYTES || reply.as_bytes().contains(&0) {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(reply)
}

/// Validates an inbound remote [`PushMessageRecord`] (`id`, optional `title`/`body`/`url`, and
/// `data`) with zero heap allocation.
#[inline]
pub fn validate_push_message(msg: &PushMessageRecord) -> Result<(), NvModStatus> {
    validate_notification_id(&msg.id)?;
    if let Some(title) = msg.title.as_deref()
        && (title.len() > MAX_NOTIFICATION_TITLE_BYTES || title.as_bytes().contains(&0))
    {
        return Err(NvModStatus::InvalidArg);
    }
    if let Some(body) = msg.body.as_deref()
        && (body.len() > MAX_NOTIFICATION_BODY_BYTES || body.as_bytes().contains(&0))
    {
        return Err(NvModStatus::InvalidArg);
    }
    if let Some(url) = msg.url.as_deref() {
        validate_notification_url(url)?;
    }
    validate_notification_data(&msg.data)
}

/// Validates a [`NotificationChannelSpec`] with zero heap allocation.
#[inline]
pub fn validate_notification_channel(ch: &NotificationChannelSpec) -> Result<(), NvModStatus> {
    validate_notification_channel_id(&ch.id)?;
    if ch.name.len() > MAX_NOTIFICATION_CHANNEL_NAME_BYTES
        || ch.name.as_bytes().contains(&0)
        || !has_visible_content(&ch.name)
    {
        return Err(NvModStatus::InvalidArg);
    }
    if let Some(desc) = ch.description.as_deref()
        && (desc.len() > MAX_NOTIFICATION_CHANNEL_DESC_BYTES || desc.as_bytes().contains(&0))
    {
        return Err(NvModStatus::InvalidArg);
    }
    if let Some(group) = ch.group_id.as_deref() {
        validate_notification_channel_id(group)?;
    }
    Ok(())
}

/// Validates a [`PushRegisterConfig`] with zero heap allocation.
#[inline]
pub fn validate_push_register_config(cfg: &PushRegisterConfig) -> Result<(), NvModStatus> {
    if let Some(vapid) = cfg.vapid_public_key.as_deref()
        && (vapid.is_empty()
            || vapid.len() > MAX_NOTIFICATION_PUSH_TOKEN_BYTES
            || has_disallowed_uri_chars(vapid)
            || !has_visible_content(vapid))
    {
        return Err(NvModStatus::InvalidArg);
    }
    if let Some(sw) = cfg.service_worker_path.as_deref()
        && !is_valid_uri(sw, MAX_NOTIFICATION_URL_BYTES)
    {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Validates a [`NotificationRequest`] without allocating on either the valid or error path.
#[inline]
pub fn validate_notification_request(req: &NotificationRequest) -> Result<(), NvModStatus> {
    validate_notification_id(&req.id)?;

    if req.title.len() > MAX_NOTIFICATION_TITLE_BYTES
        || req.title.as_bytes().contains(&0)
        || !has_visible_content(&req.title)
    {
        return Err(NvModStatus::InvalidArg);
    }

    if req.body.len() > MAX_NOTIFICATION_BODY_BYTES || req.body.as_bytes().contains(&0) {
        return Err(NvModStatus::InvalidArg);
    }

    if let Some(subtitle) = req.subtitle.as_deref()
        && (subtitle.len() > MAX_NOTIFICATION_SUBTITLE_BYTES || subtitle.as_bytes().contains(&0))
    {
        return Err(NvModStatus::InvalidArg);
    }

    if let Some(tag) = req.tag.as_deref() {
        validate_notification_tag(tag)?;
    }

    if let Some(channel_id) = req.channel_id.as_deref() {
        validate_notification_channel_id(channel_id)?;
    }

    if let Some(url) = req.url.as_deref() {
        validate_notification_url(url)?;
    }

    if let Some(trigger) = req.trigger.as_ref() {
        validate_notification_trigger(trigger)?;
    }

    if req.actions.len() > MAX_NOTIFICATION_ACTIONS {
        return Err(NvModStatus::InvalidArg);
    }
    for (i, action) in req.actions.iter().enumerate() {
        validate_notification_action(action)?;
        // Reject duplicate action IDs in O(N^2) where N <= 4 (zero allocation).
        for prev in &req.actions[..i] {
            if prev.id == action.id {
                return Err(NvModStatus::InvalidArg);
            }
        }
    }

    if req.attachments.len() > MAX_NOTIFICATION_ATTACHMENTS {
        return Err(NvModStatus::InvalidArg);
    }
    for att in &req.attachments {
        validate_notification_attachment(att)?;
    }

    validate_notification_data(&req.data)?;
    if let Some(live) = req.live.as_ref() {
        validate_live_notification(live)?;
    }
    Ok(())
}

/// Validates a [`LiveNotification`] payload (zero allocation).
pub fn validate_live_notification(live: &LiveNotification) -> Result<(), NvModStatus> {
    if let Some(label) = live.compact_label.as_deref()
        && (label.len() > MAX_NOTIFICATION_LIVE_COMPACT_LABEL_BYTES || label.as_bytes().contains(&0))
    {
        return Err(NvModStatus::InvalidArg);
    }
    if let Some(kind) = live.kind.as_deref() {
        validate_notification_id(kind)?;
    }
    if live.state_bytes.len() > MAX_NOTIFICATION_LIVE_STATE_BYTES {
        return Err(NvModStatus::InvalidArg);
    }
    if let Some(prog) = live.progress.as_ref() {
        if let Some(v) = prog.value
            && (!v.is_finite() || !(0.0..=1.0).contains(&v))
        {
            return Err(NvModStatus::InvalidArg);
        }
        if prog.segments.len() > MAX_NOTIFICATION_LIVE_SEGMENTS
            || prog.milestones.len() > MAX_NOTIFICATION_LIVE_MILESTONES
        {
            return Err(NvModStatus::InvalidArg);
        }
        for ms in &prog.milestones {
            if !ms.position.is_finite() || !(0.0..=1.0).contains(&ms.position) {
                return Err(NvModStatus::InvalidArg);
            }
        }
        if let Some(icons) = prog.icons.as_ref() {
            for uri in [
                icons.tracker.as_deref(),
                icons.start.as_deref(),
                icons.end.as_deref(),
            ]
            .into_iter()
            .flatten()
            {
                if uri.is_empty()
                    || uri.len() > MAX_NOTIFICATION_ATTACHMENT_URI_BYTES
                    || uri.bytes().any(is_ascii_control)
                {
                    return Err(NvModStatus::InvalidArg);
                }
            }
        }
    }
    Ok(())
}

/// Validates `req` and strips disallowed ASCII/Unicode control and Bidi characters in place.
///
/// Control-only or whitespace-only subtitles/placeholders are normalized to `None`.
/// On already-clean requests, performs zero extra heap allocations.
pub fn sanitize_notification_request(
    mut req: NotificationRequest,
) -> Result<NotificationRequest, NvModStatus> {
    validate_notification_request(&req)?;

    if let Cow::Owned(clean) = sanitize_single_line(&req.title) {
        req.title = clean;
    }
    if let Cow::Owned(clean) = sanitize_body(&req.body) {
        req.body = clean;
    }
    if let Some(subtitle) = req.subtitle.as_mut() {
        if let Cow::Owned(clean) = sanitize_single_line(subtitle) {
            *subtitle = clean;
        }
        if !has_visible_content(subtitle) {
            req.subtitle = None;
        }
    }
    for action in &mut req.actions {
        if let Cow::Owned(clean) = sanitize_single_line(&action.label) {
            action.label = clean;
        }
        if let Some(ph) = action.input_placeholder.as_mut() {
            if let Cow::Owned(clean) = sanitize_single_line(ph) {
                *ph = clean;
            }
            if !has_visible_content(ph) {
                action.input_placeholder = None;
            }
        }
        if let Some(submit) = action.submit_label.as_mut() {
            if let Cow::Owned(clean) = sanitize_single_line(submit) {
                *submit = clean;
            }
            if !has_visible_content(submit) {
                action.submit_label = None;
            }
        }
    }
    for entry in &mut req.data {
        if let Cow::Owned(clean) = sanitize_body(&entry.value) {
            entry.value = clean;
        }
    }
    if let Some(live) = req.live.as_mut()
        && let Some(label) = live.compact_label.as_mut()
    {
        if let Cow::Owned(clean) = sanitize_single_line(label) {
            *label = clean;
        }
        if !has_visible_content(label) {
            live.compact_label = None;
        }
    }
    Ok(req)
}

/// Validates and sanitizes a [`NotificationChannelSpec`] in place (zero extra allocs when clean).
pub fn sanitize_notification_channel(
    mut ch: NotificationChannelSpec,
) -> Result<NotificationChannelSpec, NvModStatus> {
    validate_notification_channel(&ch)?;
    if let Cow::Owned(clean) = sanitize_single_line(&ch.name) {
        ch.name = clean;
    }
    if let Some(desc) = ch.description.as_mut() {
        if let Cow::Owned(clean) = sanitize_single_line(desc) {
            *desc = clean;
        }
        if !has_visible_content(desc) {
            ch.description = None;
        }
    }
    Ok(ch)
}

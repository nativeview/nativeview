//! Shared notification validation policy (`NOTIFICATIONS_POLICY`) and Direct-FFI contract
//! (`NotificationsRules`).
//!
//! Every notification ingress passes through [`NotificationsRules`] (`contract = "crate::NotificationsRules"`),
//! ensuring identical bounds and UTF-8 / control-character safety across Rust, Apple, Linux, Windows,
//! Android, Dart, and Web leaves.

use std::cell::Cell;

use nativeview_abi::NvModStatus;
use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

pub use crate::queues::{PendingNotificationEventQueue, PendingPushMessageQueue, data_entry};
use crate::spec::{
    NotificationChannelSpec, NotificationRequest, NotificationsContract, PushRegisterConfig,
    PushRegistration,
};
pub use crate::validate::{
    sanitize_body, sanitize_notification_channel, sanitize_notification_request,
    sanitize_single_line, validate_notification_action, validate_notification_action_id,
    validate_notification_attachment, validate_notification_channel,
    validate_notification_channel_id, validate_notification_data, validate_notification_id,
    validate_notification_id_utf8, validate_notification_reply, validate_notification_request,
    validate_notification_tag, validate_notification_trigger, validate_notification_url,
    validate_push_message, validate_push_register_config,
};

nativeview_abi::nv_policy! {
    /// Shared notification limits and event queue capacity consumed by all host leaves
    /// (`nativeview_notifications::contract`).
    pub policy NOTIFICATIONS_POLICY = "notifications" in PolicyHome::Module("notifications"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/notifications/cxx/include/",
        },
        PolicyConsumer {
            lang: PolicyLang::JavaScript,
            path: "packages/modules/notifications/web/js/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/notifications/android/src/main/java/io/github/nativeview/notifications/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/notifications/dart/lib/src/",
        },
    ];
    /// Maximum number of queued click/dismiss/push events (or tracked host entries) retained per host; oldest evicted on overflow.
    pub const MAX_NOTIFICATION_PENDING_EVENTS: usize = 64;
    /// Maximum number of interactive actions per notification.
    pub const MAX_NOTIFICATION_ACTIONS: usize = 4;
    /// Maximum UTF-8 byte length of a notification identifier (`id`).
    pub const MAX_NOTIFICATION_ID_BYTES: usize = 128;
    /// Maximum UTF-8 byte length of a notification title (`title`).
    pub const MAX_NOTIFICATION_TITLE_BYTES: usize = 256;
    /// Maximum UTF-8 byte length of a notification body (`body`).
    pub const MAX_NOTIFICATION_BODY_BYTES: usize = 2_048;
    /// Maximum UTF-8 byte length of an optional notification subtitle (`subtitle`).
    pub const MAX_NOTIFICATION_SUBTITLE_BYTES: usize = 256;
    /// Maximum UTF-8 byte length of an optional grouping tag (`tag`).
    pub const MAX_NOTIFICATION_TAG_BYTES: usize = 128;
    /// Maximum UTF-8 byte length of a single action identifier (`action.id`).
    pub const MAX_NOTIFICATION_ACTION_ID_BYTES: usize = 64;
    /// Maximum UTF-8 byte length of a single action label or input placeholder.
    pub const MAX_NOTIFICATION_ACTION_LABEL_BYTES: usize = 64;
    /// Maximum UTF-8 byte length of an inline text reply payload.
    pub const MAX_NOTIFICATION_REPLY_BYTES: usize = 1_024;
    /// Maximum number of media attachments per notification.
    pub const MAX_NOTIFICATION_ATTACHMENTS: usize = 4;
    /// Maximum UTF-8 byte length of an attachment URI.
    pub const MAX_NOTIFICATION_ATTACHMENT_URI_BYTES: usize = 1_024;
    /// Maximum UTF-8 byte length of a deep-link URL attached to a notification.
    pub const MAX_NOTIFICATION_URL_BYTES: usize = 2_048;
    /// Maximum UTF-8 byte length of a custom channel identifier.
    pub const MAX_NOTIFICATION_CHANNEL_ID_BYTES: usize = 64;
    /// Maximum UTF-8 byte length of a custom channel display name.
    pub const MAX_NOTIFICATION_CHANNEL_NAME_BYTES: usize = 128;
    /// Maximum UTF-8 byte length of a custom channel description.
    pub const MAX_NOTIFICATION_CHANNEL_DESC_BYTES: usize = 512;
    /// Maximum number of key-value metadata entries per notification or push message.
    pub const MAX_NOTIFICATION_DATA_ENTRIES: usize = 16;
    /// Maximum UTF-8 byte length of one metadata key.
    pub const MAX_NOTIFICATION_DATA_KEY_BYTES: usize = 64;
    /// Maximum UTF-8 byte length of one metadata value.
    pub const MAX_NOTIFICATION_DATA_VALUE_BYTES: usize = 512;
    /// Maximum UTF-8 byte length of an attachment MIME type hint (e.g. `"image/png"`).
    pub const MAX_NOTIFICATION_MIME_TYPE_BYTES: usize = 128;
    /// Maximum UTF-8 byte length of a remote push token, endpoint, or VAPID key.
    pub const MAX_NOTIFICATION_PUSH_TOKEN_BYTES: usize = 4_096;
    /// Maximum UTF-8 byte length of a live notification compact label (`compact_label`).
    pub const MAX_NOTIFICATION_LIVE_COMPACT_LABEL_BYTES: usize = 64;
    /// Maximum number of segments on a live notification progress track.
    pub const MAX_NOTIFICATION_LIVE_SEGMENTS: usize = 32;
    /// Maximum number of milestones on a live notification progress track.
    pub const MAX_NOTIFICATION_LIVE_MILESTONES: usize = 16;
    /// Maximum raw byte length of `LiveNotification::state_bytes` (fits APNs 4 KiB base64 budget).
    pub const MAX_NOTIFICATION_LIVE_STATE_BYTES: usize = 2_400;
    /// Maximum number of scheduled notifications tracked/returned by `list_pending`.
    pub const MAX_NOTIFICATION_PENDING_LIST: usize = 64;
}

/// Maximum number of queued click/dismiss events retained in [`PendingNotificationEventQueue`].
pub const MAX_PENDING_EVENTS: usize = MAX_NOTIFICATION_PENDING_EVENTS;

/// Contract method whose argument was just validated by [`NotificationsRules`] on this thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValidatedArg {
    None,
    Request,
    Channel,
    NotificationId,
    ChannelId,
    PushConfig,
}

thread_local! {
    static VALIDATED_ARG: Cell<ValidatedArg> = const { Cell::new(ValidatedArg::None) };
}

/// Marks the argument of one contract method as validated for the duration of `next(..)`.
struct ContractScopeGuard(ValidatedArg);

impl ContractScopeGuard {
    #[inline]
    fn enter(arg: ValidatedArg) -> Self {
        Self(VALIDATED_ARG.with(|slot| slot.replace(arg)))
    }
}

impl Drop for ContractScopeGuard {
    #[inline]
    fn drop(&mut self) {
        VALIDATED_ARG.with(|slot| slot.set(self.0));
    }
}

/// Consumes the one-shot "already validated" marker for `arg`.
///
/// Returns `true` only for the first backend check of the same method kind directly inside a
/// [`NotificationsRules`] hook; nested calls (another method, another host, or a second call of the
/// same method) observe the cleared marker and validate again.
#[inline]
fn take_validated(arg: ValidatedArg) -> bool {
    VALIDATED_ARG.with(|slot| {
        let hit = slot.get() == arg;
        if hit {
            slot.set(ValidatedArg::None);
        }
        hit
    })
}

/// Sanitizes `req` unless it was just validated by [`NotificationsRules::schedule_or_show`].
#[inline]
pub fn sanitize_notification_request_if_unchecked(
    req: NotificationRequest,
) -> Result<NotificationRequest, NvModStatus> {
    if take_validated(ValidatedArg::Request) {
        Ok(req)
    } else {
        sanitize_notification_request(req)
    }
}

/// Sanitizes `ch` unless it was just validated by [`NotificationsRules::upsert_channel`].
#[inline]
pub fn sanitize_notification_channel_if_unchecked(
    ch: NotificationChannelSpec,
) -> Result<NotificationChannelSpec, NvModStatus> {
    if take_validated(ValidatedArg::Channel) {
        Ok(ch)
    } else {
        sanitize_notification_channel(ch)
    }
}

/// Validates `id` unless it was just validated by [`NotificationsRules::cancel_notification`].
#[inline]
pub fn validate_notification_id_if_unchecked(id: &str) -> Result<&str, NvModStatus> {
    if take_validated(ValidatedArg::NotificationId) {
        Ok(id)
    } else {
        validate_notification_id(id)
    }
}

/// Validates `channel_id` unless it was just validated by [`NotificationsRules::delete_channel`].
#[inline]
pub fn validate_notification_channel_id_if_unchecked(id: &str) -> Result<&str, NvModStatus> {
    if take_validated(ValidatedArg::ChannelId) {
        Ok(id)
    } else {
        validate_notification_channel_id(id)
    }
}

/// Validates `cfg` unless it was just validated by [`NotificationsRules::register_push`].
#[inline]
pub fn validate_push_register_config_if_unchecked(
    cfg: &PushRegisterConfig,
) -> Result<(), NvModStatus> {
    if take_validated(ValidatedArg::PushConfig) {
        Ok(())
    } else {
        validate_push_register_config(cfg)
    }
}

/// Spec contract (`contract = "crate::NotificationsRules"`): enforces single-source validation and
/// control-character sanitization before every mutating call across all platform leaves and
/// in-process callers.
#[derive(Debug, Clone, Copy, Default)]
pub struct NotificationsRules;

impl NotificationsContract for NotificationsRules {
    #[inline]
    fn schedule_or_show(
        request: NotificationRequest,
        mut next: impl FnMut(NotificationRequest) -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        let clean = sanitize_notification_request(request)?;
        let _guard = ContractScopeGuard::enter(ValidatedArg::Request);
        next(clean)
    }

    #[inline]
    fn cancel_notification(
        id: &str,
        mut next: impl FnMut(&str) -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        let valid = validate_notification_id(id)?;
        let _guard = ContractScopeGuard::enter(ValidatedArg::NotificationId);
        next(valid)
    }

    #[inline]
    fn upsert_channel(
        channel: NotificationChannelSpec,
        mut next: impl FnMut(NotificationChannelSpec) -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        let clean = sanitize_notification_channel(channel)?;
        let _guard = ContractScopeGuard::enter(ValidatedArg::Channel);
        next(clean)
    }

    #[inline]
    fn delete_channel(
        channel_id: &str,
        mut next: impl FnMut(&str) -> Result<(), NvModStatus>,
    ) -> Result<(), NvModStatus> {
        let valid = validate_notification_channel_id(channel_id)?;
        let _guard = ContractScopeGuard::enter(ValidatedArg::ChannelId);
        next(valid)
    }

    #[inline]
    fn register_push(
        config: PushRegisterConfig,
        on_done: Box<dyn FnOnce(Result<PushRegistration, NvModStatus>) + Send>,
        next: impl FnOnce(
            PushRegisterConfig,
            Box<dyn FnOnce(Result<PushRegistration, NvModStatus>) + Send>,
        ) -> Option<u64>,
    ) -> Option<u64> {
        if let Err(err) = validate_push_register_config(&config) {
            on_done(Err(err));
            return None;
        }
        let _guard = ContractScopeGuard::enter(ValidatedArg::PushConfig);
        next(config, on_done)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn policy_generated_c_header_matches_rust_constants() {
        let header = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("cxx/include/nv/notifications/nv_notifications_policy.generated.h");
        let Ok(text) = std::fs::read_to_string(&header) else {
            return;
        };
        for (name, val) in [
            (
                "NV_MAX_NOTIFICATION_PENDING_EVENTS",
                MAX_NOTIFICATION_PENDING_EVENTS,
            ),
            ("NV_MAX_NOTIFICATION_ACTIONS", MAX_NOTIFICATION_ACTIONS),
            ("NV_MAX_NOTIFICATION_ID_BYTES", MAX_NOTIFICATION_ID_BYTES),
            (
                "NV_MAX_NOTIFICATION_TITLE_BYTES",
                MAX_NOTIFICATION_TITLE_BYTES,
            ),
            (
                "NV_MAX_NOTIFICATION_BODY_BYTES",
                MAX_NOTIFICATION_BODY_BYTES,
            ),
            (
                "NV_MAX_NOTIFICATION_SUBTITLE_BYTES",
                MAX_NOTIFICATION_SUBTITLE_BYTES,
            ),
            ("NV_MAX_NOTIFICATION_TAG_BYTES", MAX_NOTIFICATION_TAG_BYTES),
            (
                "NV_MAX_NOTIFICATION_ACTION_ID_BYTES",
                MAX_NOTIFICATION_ACTION_ID_BYTES,
            ),
            (
                "NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES",
                MAX_NOTIFICATION_ACTION_LABEL_BYTES,
            ),
            (
                "NV_MAX_NOTIFICATION_REPLY_BYTES",
                MAX_NOTIFICATION_REPLY_BYTES,
            ),
            (
                "NV_MAX_NOTIFICATION_ATTACHMENTS",
                MAX_NOTIFICATION_ATTACHMENTS,
            ),
            (
                "NV_MAX_NOTIFICATION_ATTACHMENT_URI_BYTES",
                MAX_NOTIFICATION_ATTACHMENT_URI_BYTES,
            ),
            ("NV_MAX_NOTIFICATION_URL_BYTES", MAX_NOTIFICATION_URL_BYTES),
            (
                "NV_MAX_NOTIFICATION_CHANNEL_ID_BYTES",
                MAX_NOTIFICATION_CHANNEL_ID_BYTES,
            ),
            (
                "NV_MAX_NOTIFICATION_CHANNEL_NAME_BYTES",
                MAX_NOTIFICATION_CHANNEL_NAME_BYTES,
            ),
            (
                "NV_MAX_NOTIFICATION_CHANNEL_DESC_BYTES",
                MAX_NOTIFICATION_CHANNEL_DESC_BYTES,
            ),
            (
                "NV_MAX_NOTIFICATION_DATA_ENTRIES",
                MAX_NOTIFICATION_DATA_ENTRIES,
            ),
            (
                "NV_MAX_NOTIFICATION_DATA_KEY_BYTES",
                MAX_NOTIFICATION_DATA_KEY_BYTES,
            ),
            (
                "NV_MAX_NOTIFICATION_DATA_VALUE_BYTES",
                MAX_NOTIFICATION_DATA_VALUE_BYTES,
            ),
            (
                "NV_MAX_NOTIFICATION_MIME_TYPE_BYTES",
                MAX_NOTIFICATION_MIME_TYPE_BYTES,
            ),
            (
                "NV_MAX_NOTIFICATION_PUSH_TOKEN_BYTES",
                MAX_NOTIFICATION_PUSH_TOKEN_BYTES,
            ),
            (
                "NV_MAX_NOTIFICATION_PENDING_LIST",
                MAX_NOTIFICATION_PENDING_LIST,
            ),
        ] {
            let expected = format!("#define {name} {val}u");
            assert!(
                text.contains(&expected),
                "generated policy header {} missing `{expected}`",
                header.display()
            );
        }
    }
}

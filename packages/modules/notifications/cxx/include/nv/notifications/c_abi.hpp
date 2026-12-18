#pragma once

// C++ <-> `nv_notifications_core_abi.generated.h` marshalling shared by C++ hosts whose OS core
// speaks the generated `NvNotifC*` records.

#include <nv/notifications/NotificationsHybridSpec.generated.hpp>
#include <nv/notifications/nv_notifications_core_abi.generated.h>
#include <nv/notifications/nv_notifications_policy.generated.h>

#include <array>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace nv::notifications_detail {

[[nodiscard]] inline NvNotifCStr c_str(std::string_view s) noexcept {
  return s.empty() ? NvNotifCStr{nullptr, 0u}
                   : NvNotifCStr{reinterpret_cast<const uint8_t*>(s.data()), s.size()};
}

[[nodiscard]] inline NvNotifCStr c_opt_str(const std::optional<std::string>& s) noexcept {
  return s.has_value() ? c_str(std::string_view(*s)) : NvNotifCStr{nullptr, 0u};
}

[[nodiscard]] inline std::string_view view(NvNotifCStr s) noexcept {
  return (s.ptr == nullptr || s.len == 0u)
             ? std::string_view{}
             : std::string_view(reinterpret_cast<const char*>(s.ptr), s.len);
}

[[nodiscard]] inline std::optional<std::string> opt_string(NvNotifCStr s) {
  const auto v = view(s);
  return v.empty() ? std::nullopt : std::optional<std::string>(std::string(v));
}

[[nodiscard]] inline std::vector<nv::hybrid::NotificationDataEntry> data_entries(
    const NvNotifCDataEntry* data, size_t count) {
  std::vector<nv::hybrid::NotificationDataEntry> out;
  out.reserve(count);
  for (size_t i = 0u; data != nullptr && i < count; ++i) {
    out.push_back({std::string(view(data[i].key)), std::string(view(data[i].value))});
  }
  return out;
}

[[nodiscard]] inline NvNotifCLive to_c_live(const nv::hybrid::LiveNotification& live) noexcept {
  NvNotifCLive out{};
  out.rev = live.rev;
  out.compact_label = c_opt_str(live.compactLabel);
  out.phase = static_cast<uint8_t>(live.phase);
  if (live.progress.has_value()) {
    out.has_progress = 1u;
    if (live.progress->value.has_value()) {
      out.progress_value = *live.progress->value;
      out.progress_indeterminate = 0u;
    } else {
      out.progress_indeterminate = 1u;
    }
    if (live.progress->accentRgba.has_value()) {
      out.has_accent = 1u;
      out.accent_rgba = *live.progress->accentRgba;
    }
  }
  if (live.timer.has_value()) {
    out.has_timer = 1u;
    out.timer_target_unix_ms = live.timer->targetUnixMs;
    out.timer_count_down = live.timer->countDown ? 1u : 0u;
  }
  if (live.dismissAfterEpochS.has_value()) {
    out.has_dismiss_after = 1u;
    out.dismiss_after_epoch_s = *live.dismissAfterEpochS;
  }
  if (live.staleAfterEpochS.has_value()) {
    out.has_stale_after = 1u;
    out.stale_after_epoch_s = *live.staleAfterEpochS;
  }
  return out;
}

/// Borrowed `NvNotifCShowRequest` view over a `NotificationRequest` (valid while it lives). The
/// first image attachment becomes `image_uri`. The C core performs the full v2 validation; only
/// fixed-capacity bounds are enforced here.
class CShowRequest final {
 public:
  explicit CShowRequest(const nv::hybrid::NotificationRequest& r) {
    if (r.actions.size() > actions_.size() || r.data.size() > data_.size()) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "too many notification actions or data");
    }
    for (size_t i = 0u; i < r.actions.size(); ++i) {
      actions_[i] = NvNotifCAction{};
      actions_[i].id = c_str(r.actions[i].id);
      actions_[i].label = c_str(r.actions[i].label);
      actions_[i].foreground = r.actions[i].foreground ? 1u : 0u;
      actions_[i].kind = static_cast<uint8_t>(r.actions[i].kind);
    }
    for (size_t i = 0u; i < r.data.size(); ++i) {
      data_[i] = NvNotifCDataEntry{c_str(r.data[i].key), c_str(r.data[i].value)};
    }
    req_.id = c_str(r.id);
    req_.title = c_str(r.title);
    req_.body = c_str(r.body);
    req_.subtitle = c_opt_str(r.subtitle);
    req_.tag = c_opt_str(r.tag);
    req_.url = c_opt_str(r.url);
    for (const auto& att : r.attachments) {
      if (att.kind == nv::hybrid::NotificationAttachmentKind::Image) {
        req_.image_uri = c_str(att.uri);
        break;
      }
    }
    req_.actions = r.actions.empty() ? nullptr : actions_.data();
    req_.action_count = r.actions.size();
    req_.data = r.data.empty() ? nullptr : data_.data();
    req_.data_count = r.data.size();
    if (r.trigger.has_value()) {
      const auto& t = *r.trigger;
      req_.has_trigger = 1u;
      req_.trigger.kind = static_cast<uint8_t>(t.kind);
      req_.trigger.value_i64 = t.valueI64;
      req_.trigger.hour = t.hour;
      req_.trigger.minute = t.minute;
      req_.trigger.weekday = t.weekday;
      req_.trigger.repeats = t.repeats ? 1u : 0u;
      req_.trigger.exact = t.exact ? 1u : 0u;
    }
    if (r.badge.has_value()) {
      req_.has_badge = 1u;
      req_.badge = *r.badge;
    }
    req_.urgency = static_cast<uint8_t>(r.urgency);
    req_.silent = r.silent ? 1u : 0u;
    if (r.live.has_value()) {
      live_ = to_c_live(*r.live);
      req_.live = &live_;
    }
  }

  CShowRequest(const CShowRequest&) = delete;
  CShowRequest& operator=(const CShowRequest&) = delete;

  [[nodiscard]] const NvNotifCShowRequest* get() const noexcept { return &req_; }

 private:
  NvNotifCShowRequest req_{};
  NvNotifCLive live_{};
  std::array<NvNotifCAction, NV_MAX_NOTIFICATION_ACTIONS> actions_{};
  std::array<NvNotifCDataEntry, NV_MAX_NOTIFICATION_DATA_ENTRIES> data_{};
};

/// Owned `NotificationEventRecord` copy of a C core event (`kind` must already be valid).
[[nodiscard]] inline nv::hybrid::NotificationEventRecord event_record(const NvNotifCEvent& ev,
                                                                      uint32_t no_action_index) {
  nv::hybrid::NotificationEventRecord rec{};
  rec.kind = static_cast<nv::hybrid::NotificationEventKind>(ev.kind);
  rec.id = std::string(view(ev.id));
  rec.actionId = opt_string(ev.action_id);
  if (ev.action_index != no_action_index) rec.actionIndex = ev.action_index;
  rec.replyText = opt_string(ev.reply);
  rec.url = opt_string(ev.url);
  rec.data = data_entries(ev.data, ev.data_count);
  rec.isRemote = ev.is_remote != 0u;
  rec.foreground = ev.foreground != 0u;
  return rec;
}

/// Owned `PushMessageRecord` copy of a C core push message.
[[nodiscard]] inline nv::hybrid::PushMessageRecord push_message_record(const NvNotifCPushMessage& m) {
  nv::hybrid::PushMessageRecord rec{};
  rec.id = std::string(view(m.id));
  rec.title = opt_string(m.title);
  rec.body = opt_string(m.body);
  rec.url = opt_string(m.url);
  rec.silent = m.silent != 0u;
  rec.data = data_entries(m.data, m.data_count);
  rec.receivedUnixMs = m.received_unix_ms;
  return rec;
}

/// `NvNotifCPushMessageCb` that copies each push message into `Sink::push_message` (`ctx` is the
/// `Sink`); exceptions never cross the C callback boundary.
template <class Sink>
void push_message_to(void* ctx, const NvNotifCPushMessage* msg) noexcept {
  if (ctx == nullptr || msg == nullptr) return;
  try {
    static_cast<Sink*>(ctx)->push_message(push_message_record(*msg));
  } catch (...) {
  }
}

}  // namespace nv::notifications_detail

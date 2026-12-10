// Shared declarations of the Linux notifications showcase: `main.cpp` (GTK4 UI) and
// `probes.cpp` (headless `--self-test` probes).
#pragma once

#include <atomic>
#include <cstdint>
#include <cstring>
#include <exception>
#include <iostream>
#include <memory>
#include <mutex>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include <gtk/gtk.h>

#include <nv/host/testing/direct_probe.hpp>
#include <nv/host/testing/showcase_pixels.hpp>
#include <nv/notifications/linux/host.h>
#include <nv/notifications/nv_notifications_policy.generated.h>

namespace nv_showcase {

using nv::host::testing::expect_direct_error;
using nv::hybrid::NotificationAction;
using nv::hybrid::NotificationActionKind;
using nv::hybrid::NotificationEventKind;
using nv::hybrid::NotificationEventRecord;
using nv::hybrid::NotificationPermission;
using nv::hybrid::NotificationRequest;
using nv::hybrid::NotificationUrgency;
using nv::notifications::linux_host::LinuxNotificationsHost;

inline constexpr NvSurfaceToken kSurface{1u, 1u};

const char* permission_name(NotificationPermission perm) noexcept;
std::vector<NotificationAction> default_actions();
// One log line for an interaction event (kind, action, foreground/background, reply, url, data).
std::string describe_event(const NotificationEventRecord& ev);
NotificationRequest make_valid_request();
bool verify_policy_validation_probes(LinuxNotificationsHost& host, std::string* detail);
int run_self_test();

struct UiLogSink {
  std::atomic<bool> alive{false};
  GtkTextBuffer* buffer = nullptr;

  void append_on_main(const std::string& line) noexcept {
    try {
      if (!alive.load(std::memory_order_acquire) || buffer == nullptr) return;
      GtkTextIter end{};
      gtk_text_buffer_get_end_iter(buffer, &end);
      const std::string text = line + "\n";
      gtk_text_buffer_insert(buffer, &end, text.c_str(), static_cast<int>(text.size()));
    } catch (...) {
    }
  }
};

struct IdleLogPayload {
  std::shared_ptr<UiLogSink> ui_log;
  std::string line;
};

void destroy_idle_payload(gpointer data) noexcept;
gboolean on_idle_append_log(gpointer data) noexcept;

/// Direct-FFI event sink that decodes pushed events into log lines (and the GUI log).
struct EventCollector {
  std::mutex mu;
  std::vector<std::string> lines;
  std::shared_ptr<UiLogSink> ui_log;

  static int32_t on_direct_event(void* ctx, NvSurfaceToken, NvHostServiceId service_id,
                                 uint32_t event_id, uint32_t, const uint8_t* ptr,
                                 size_t len) noexcept;
};

}  // namespace nv_showcase

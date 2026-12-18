#pragma once

// Headless self-test runner and shared showcase helpers for `linking_qt_showcase`.
#include <atomic>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <exception>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <thread>
#include <unistd.h>
#include <utility>
#include <vector>

#include <QApplication>
#include <QCoreApplication>
#include <QFileOpenEvent>
#include <QUrl>

#include <nv/host/testing/direct_probe.hpp>
#include <nv/linking/linux/core.h>
#include <nv/linking/linux/host.hpp>
#include <nv/linking/nv_deep_link_policy.generated.h>
#include <nv/linking/qt/file_open.hpp>

namespace linking_qt_showcase {

using nv::linking_linux::LinuxLinkingHost;
using nv::linking_qt::QtFileOpenBridge;

inline constexpr NvSurfaceToken kSurfaceA{1u, 1u};
inline constexpr NvSurfaceToken kSurfaceB{2u, 1u};

struct WakeCounter {
  std::atomic<uint32_t> count{0u};
  std::atomic<uint32_t> last_event_id{0u};
};

inline int32_t on_direct_event(
    void* ctx,
    NvSurfaceToken /*surface*/,
    uint32_t /*iface_id*/,
    uint32_t event_id,
    uint32_t /*flags*/,
    const uint8_t* /*payload*/,
    size_t /*payload_len*/) noexcept {
  auto* counter = static_cast<WakeCounter*>(ctx);
  if (counter != nullptr) {
    counter->last_event_id.store(event_id, std::memory_order_relaxed);
    counter->count.fetch_add(1u, std::memory_order_release);
  }
  return NV_MOD_OK;
}

inline void on_ipc_url(void* ctx, const uint8_t* ptr, size_t len) noexcept {
  try {
    auto* host = static_cast<LinuxLinkingHost*>(ctx);
    if (host != nullptr && ptr != nullptr && len > 0u) {
      (void)host->deliver_incoming_url(
          std::string_view(reinterpret_cast<const char*>(ptr), len));
    }
  } catch (const nv::host::DirectError&) {
  } catch (const std::exception&) {
  } catch (...) {
  }
}

struct HookGuard {
  NvLinkingLinuxUrlHook* hook = nullptr;
  std::shared_ptr<std::atomic<bool>> alive_flag{};
  explicit HookGuard(
      NvLinkingLinuxUrlHook* h,
      std::shared_ptr<std::atomic<bool>> alive = {}) noexcept
      : hook(h), alive_flag(std::move(alive)) {}
  ~HookGuard() noexcept { reset(); }
  HookGuard(const HookGuard&) = delete;
  HookGuard& operator=(const HookGuard&) = delete;
  void reset() noexcept {
    if (alive_flag != nullptr) {
      alive_flag->store(false, std::memory_order_release);
    }
    if (hook != nullptr) {
      nv_linking_linux_uninstall_inbound_hook(hook);
      hook = nullptr;
    }
  }
};

inline std::string make_oversized_url() {
  std::string out = "https://example.com/";
  out.append(NV_MAX_URL_BYTES + 1u - out.size(), 'a');
  return out;
}

inline std::string make_nul_url() {
  std::string out = "https://example.com/a";
  out.push_back('\0');
  out.append("b");
  return out;
}

inline bool expect_syntax_rejected(
    LinuxLinkingHost& host, std::string_view url, const char* label) {
  if (host.deliver_incoming_url(url) != NV_MOD_INVALID_ARG) {
    std::cerr << "FAIL: deliver_incoming_url did not reject '" << label << "'\n";
    return false;
  }
  return nv::host::testing::check_direct_error(
      NV_MOD_INVALID_ARG, [&] { (void)host.canOpenUrl(kSurfaceA, url); }, label);
}

/// Malformed outgoing URLs: `canOpenUrl` and `openUrl` both fail with `NV_MOD_INVALID_ARG`.
inline bool expect_outgoing_rejected(
    LinuxLinkingHost& host, std::string_view url, const char* label) {
  return nv::host::testing::check_direct_error(
             NV_MOD_INVALID_ARG, [&] { (void)host.canOpenUrl(kSurfaceA, url); }, label) &&
         nv::host::testing::check_direct_error(
             NV_MOD_INVALID_ARG, [&] { host.openUrl(kSurfaceA, url); }, label);
}

/// Well-formed URLs of a blocked scheme: `canOpenUrl` answers `false` (as on every platform)
/// and `openUrl` fails with `NV_MOD_INVALID_ARG`.
inline bool expect_scheme_denied(
    LinuxLinkingHost& host, std::string_view url, const char* label) {
  if (host.canOpenUrl(kSurfaceA, url)) {
    std::cerr << "FAIL: canOpenUrl allowed blocked scheme '" << label << "'\n";
    return false;
  }
  return nv::host::testing::check_direct_error(
      NV_MOD_INVALID_ARG, [&] { host.openUrl(kSurfaceA, url); }, label);
}

inline int run_self_test(int& argc, char** argv) {
  try {
    QApplication app(argc, argv);
    WakeCounter wakes{};
    LinuxLinkingHost host;
    host.set_event_sink(NvDirectEventSink{&wakes, &on_direct_event});

    // 1a. Syntax-invalid URLs rejected on both incoming queue and outgoing queries.
    const std::string oversized = make_oversized_url();
    const std::string nul_url = make_nul_url();
    const std::pair<std::string_view, const char*> syntax_invalid[] = {
        {"", "empty"},
        {"no-scheme-here", "missing_scheme"},
        {"1http://example.com", "digit_leading_scheme"},
        {"https://example.com/bad\nline", "control_char"},
        {nul_url, "nul_byte"},
        {oversized, "oversized_url"},
    };
    for (const auto& [url, label] : syntax_invalid) {
      if (!expect_syntax_rejected(host, url, label)) return 1;
    }
    // 1b. Dangerous schemes are denied (canOpenUrl false, openUrl rejected); malformed HTTP is
    // rejected by both.
    const std::pair<std::string_view, const char*> scheme_denied[] = {
        {"javascript:alert(1)", "javascript_scheme"},
        {"file:///etc/passwd", "file_scheme"},
        {"data:text/html,hi", "data_scheme"},
    };
    for (const auto& [url, label] : scheme_denied) {
      if (!expect_scheme_denied(host, url, label)) return 1;
    }
    const std::pair<std::string_view, const char*> outgoing_blocked[] = {
        {"https:///missing-host", "missing_authority"},
        {"https://:8080/path", "empty_host_with_port"},
        {"https://user@/path", "empty_host_after_userinfo"},
        {"https://@/path", "empty_userinfo_and_host"},
        {"https://example.com:99999/ok", "port_over_65535"},
        {"https://[foo[bar]/ok", "nested_ipv6_bracket"},
        {"https://[foo]/ok", "non_ip_bracket_literal"},
        {"https://[not-an-ipv6]/ok", "non_ipv6_literal"},
        {"https://[deadbeef]/ok", "hex_without_colon"},
        {"https://[fe80::1%25]/ok", "empty_zone_id"},
        {"https://[fe80::1%en0]/ok", "unencoded_percent_zone_id"},
        {"https://[fe80::1%25en0!]/ok", "invalid_zone_id_char"},
        {"https://[:]/ok", "single_colon_ipv6"},
        {"https://[:::]/ok", "triple_colon_ipv6"},
        {"https://[1::2::3]/ok", "double_compression_ipv6"},
        {"https://[12345::1]/ok", "oversized_h16_ipv6"},
        {"https://[1:2:3:4:5:6:7:8:9]/ok", "nine_groups_ipv6"},
        {"https://[1:2:3:4:5:6:7:8::]/ok", "eight_groups_plus_double_colon"},
        {"https://[::1:2:3:4:5:6:7:8]/ok", "double_colon_plus_eight_groups"},
        {"https://[a:b]/ok", "too_few_groups_ipv6"},
        {"https://[:1]/ok", "single_leading_colon_ipv6"},
        {"https://[1:]/ok", "single_trailing_colon_ipv6"},
        {"https://[.:.]/ok", "dot_colon_dot_ipv6"},
        {"https://[192.0.2.128]/ok", "bare_ipv4_in_brackets"},
        {"https://[::999.999.999.999]/ok", "ipv4_octet_overflow"},
        {"https://[::01.2.3.4]/ok", "ipv4_leading_zero"},
        {"https://[::ffff:dead.beef]/ok", "ipv4_non_decimal"},
        {"https://[::ffff:192.0.2.128:1]/ok", "ipv4_not_trailing"},
        {"https://[1:2:3:4:5:6:7:192.0.2.128]/ok", "ipv4_embedded_nine_groups"},
        {"https://[1:2:3:4:5:6::192.0.2.128]/ok", "ipv4_embedded_zero_elision_before_ipv4"},
        {"https://[1::2:3:4:5:6:192.0.2.128]/ok", "ipv4_embedded_zero_elision_mid"},
        {"https://[:%25en0]/ok", "invalid_ipv6_with_zone_id"},
        {"https://[%25en0]/ok", "empty_ipv6_with_zone_id"},
        {"https://[fe80::1%25en%2]/ok", "truncated_pct_zone_id"},
        {"https://[fe80::1%25en%ZZ]/ok", "non_hex_pct_zone_id"},
        {"https://[v.abc]/ok", "ipvfuture_missing_version"},
        {"https://[v7.]/ok", "ipvfuture_missing_tail"},
        {"https://[vZ.abc]/ok", "ipvfuture_non_hex_version"},
        {"https://example.com\\bad", "backslash_before_query"},
    };
    for (const auto& [url, label] : outgoing_blocked) {
      if (!expect_outgoing_rejected(host, url, label)) return 1;
    }
    // Valid RFC 3986 IPv6 (+ RFC 6874 zone ID) and IPvFuture hosts pass outgoing validation.
    const std::string_view valid_ip_literals[] = {
        "https://[::]/ok",
        "https://[::1]/ok",
        "https://[::1]:443/ok",
        "https://[2001:db8::1]/ok",
        "https://[2001:db8::]/ok",
        "https://[::192.0.2.128]/ok",
        "https://[1::2:1.2.3.4]/ok",
        "https://[::ffff:192.0.2.128]/ok",
        "https://[1:2:3:4:5:6:192.0.2.128]/ok",
        "https://[2001:db8:0:0:0:0:2:1]/ok",
        "https://[fe80::1%25en0]/ok",
        "https://[fe80::1%25en0]:8443/ok",
        "https://[fe80::1%25Local%20Area]/ok",
        "https://[v7.fe80::a]/ok",
        "https://[V1f.fe80::a+b]/ok",
    };
    for (const auto url : valid_ip_literals) {
      (void)host.canOpenUrl(kSurfaceA, url);
    }
    if (wakes.count.load(std::memory_order_acquire) != 0u) {
      std::cerr << "FAIL: rejected URLs must not emit url_received wake-ups\n";
      return 1;
    }

    // 2. Live Qt `QEvent::FileOpen` forwarding via `QtFileOpenBridge`.
    {
      QtFileOpenBridge bridge(host);
      bridge.install();
      QFileOpenEvent open_ev(QUrl(QStringLiteral("nvdemo://qt/file-open?tab=1")));
      QCoreApplication::sendEvent(&app, &open_ev);
      bridge.remove();
    }
    if (wakes.count.load(std::memory_order_acquire) != 1u) {
      std::cerr << "FAIL: QFileOpenEvent did not emit url_received wake-up\n";
      return 1;
    }
    const auto from_qt = host.takePendingUrl(kSurfaceA);
    if (!from_qt.has_value() || *from_qt != "nvdemo://qt/file-open?tab=1") {
      std::cerr << "FAIL: QFileOpenEvent URL mismatch\n";
      return 1;
    }
    if (host.takePendingUrl(kSurfaceA).has_value()) {
      std::cerr << "FAIL: queue should be empty after draining QFileOpenEvent URL\n";
      return 1;
    }

    // 3. Targeted routing, `discard_surface`, launch dedupe, and bounded queue eviction.
    if (host.deliver_incoming_url("nvdemo://targeted/a", kSurfaceA) != NV_MOD_OK ||
        host.deliver_incoming_url("nvdemo://broadcast/all") != NV_MOD_OK) {
      std::cerr << "FAIL: targeted/broadcast delivery failed\n";
      return 1;
    }
    const auto b_take = host.takePendingUrl(kSurfaceB);
    if (!b_take.has_value() || *b_take != "nvdemo://broadcast/all") {
      std::cerr << "FAIL: Surface B should drain broadcast URL while targeted A remains isolated\n";
      return 1;
    }
    host.discard_surface(kSurfaceA.surface_id);
    if (host.takePendingUrl(kSurfaceA).has_value()) {
      std::cerr << "FAIL: discard_surface did not drop targeted Surface A entries\n";
      return 1;
    }

    if (host.deliver_launch_url("nvdemo://launch/start") != NV_MOD_OK ||
        host.deliver_launch_url("nvdemo://launch/start") != NV_MOD_OK) {
      std::cerr << "FAIL: deliver_launch_url failed\n";
      return 1;
    }
    const auto launch1 = host.takePendingUrl(kSurfaceA);
    if (!launch1.has_value() || *launch1 != "nvdemo://launch/start" ||
        host.takePendingUrl(kSurfaceA).has_value()) {
      std::cerr << "FAIL: deliver_launch_url did not deduplicate launch URL\n";
      return 1;
    }

    const size_t cap = static_cast<size_t>(NV_MAX_PENDING_URLS);
    for (size_t i = 0; i < cap + 4u; ++i) {
      const std::string u = "nvdemo://cap/" + std::to_string(i);
      if (host.deliver_incoming_url(u) != NV_MOD_OK) {
        std::cerr << "FAIL: bounded queue enqueue failed at " << i << "\n";
        return 1;
      }
    }
    std::vector<std::string> drained;
    while (auto next = host.takePendingUrl(kSurfaceA)) {
      drained.push_back(std::move(*next));
    }
    if (drained.size() != cap || drained.front() != "nvdemo://cap/4" ||
        drained.back() != "nvdemo://cap/" + std::to_string(cap + 3u)) {
      std::cerr << "FAIL: bounded queue eviction mismatch (size=" << drained.size() << ")\n";
      return 1;
    }

    // 4. Live POSIX AF_UNIX single-instance IPC round-trip (slash-free channel ID -> 0700 dir).
    const std::string ipc_channel =
        "nv-linking-qt-showcase-" + std::to_string(static_cast<long>(::getpid()));
    {
      HookGuard guard(nv_linking_linux_install_inbound_hook(ipc_channel.c_str(), &on_ipc_url, &host));
      if (guard.hook == nullptr) {
        std::cerr << "FAIL: nv_linking_linux_install_inbound_hook returned null\n";
        return 1;
      }

      const std::string_view bad_ipc = "not a valid url";
      const int32_t bad_rc = nv_linking_linux_forward_url(
          ipc_channel.c_str(), reinterpret_cast<const uint8_t*>(bad_ipc.data()), bad_ipc.size());
      if (bad_rc != NV_LINKING_LINUX_INVALID_ARG) {
        std::cerr << "FAIL: forward_url did not reject invalid URL (rc=" << bad_rc << ")\n";
        return 1;
      }

      const std::string_view ipc_url = "nvdemo://ipc/forwarded?source=posix";
      const int32_t fwd_rc = nv_linking_linux_forward_url(
          ipc_channel.c_str(), reinterpret_cast<const uint8_t*>(ipc_url.data()), ipc_url.size());
      if (fwd_rc != NV_LINKING_LINUX_OK) {
        std::cerr << "FAIL: nv_linking_linux_forward_url failed with rc=" << fwd_rc << "\n";
        return 1;
      }

      std::optional<std::string> received;
      for (int attempt = 0; attempt < 200; ++attempt) {
        received = host.takePendingUrl(kSurfaceA);
        if (received.has_value()) break;
        std::this_thread::sleep_for(std::chrono::milliseconds(5));
      }
      if (!received.has_value() || *received != ipc_url) {
        std::cerr << "FAIL: AF_UNIX IPC listener did not deliver forwarded URL\n";
        return 1;
      }

      guard.reset();
      const int32_t after_rc = nv_linking_linux_forward_url(
          ipc_channel.c_str(), reinterpret_cast<const uint8_t*>(ipc_url.data()), ipc_url.size());
      if (after_rc != NV_LINKING_LINUX_NOT_FOUND) {
        std::cerr << "FAIL: expected NV_LINKING_LINUX_NOT_FOUND after uninstall (rc=" << after_rc
                  << ")\n";
        return 1;
      }
    }

    host.set_event_sink(NvDirectEventSink{nullptr, nullptr});
    std::cout << "PASS: linking_qt_self_test\n";
    return 0;
  } catch (const nv::host::DirectError& err) {
    std::cerr << "FAIL: unhandled DirectError in self-test: status=" << err.code() << "\n";
    return 1;
  } catch (const std::exception& err) {
    std::cerr << "FAIL: unhandled exception in self-test: " << err.what() << "\n";
    return 1;
  } catch (...) {
    std::cerr << "FAIL: unhandled unknown exception in self-test\n";
    return 1;
  }
}

}  // namespace linking_qt_showcase

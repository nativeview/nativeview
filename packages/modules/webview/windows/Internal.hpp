// Internal Win32 WebView2 session, dynamic loader, and registry definitions shared by
// `Host.cpp` and `Handlers.cpp`.
#pragma once

#include <nv/webview/helpers.hpp>
#include <nv/webview/windows/host.hpp>

#if defined(_WIN32)
#include "com_abi.hpp"
#endif

#include <atomic>
#include <cstring>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>

namespace nv::webview_windows {

#if defined(_WIN32)
[[nodiscard]] abi::CreateEnvWithOptionsFn get_webview2_create_env() noexcept;
[[nodiscard]] std::wstring utf8_to_wide(std::string_view s);
[[nodiscard]] std::string wide_to_utf8(const wchar_t* ws);
#endif

struct WinWebViewSession {
  uint32_t session_id = 0u;
  NvSurfaceToken owner{0u, 0u};
  std::weak_ptr<WinWebViewRegistry> registry;
  std::atomic<bool> closed{false};
  std::mutex mu;
  bool allows_back_forward = true;
  bool javascript_enabled = true;
  bool ephemeral = false;
  bool is_loading = false;
  bool attached = false;
  bool has_pending_html = false;
  uint32_t progress_bps = 0u;
  std::string last_url;
  std::string pending_html;
  std::optional<std::string> user_agent;
  std::optional<std::string> data_partition;
  int width = 0;
  int height = 0;
  bool visible = false;
  void* host_hwnd = nullptr;
#if defined(_WIN32)
  abi::ICoreWebView2Environment* env = nullptr;
  abi::ICoreWebView2Controller* controller = nullptr;
  abi::ICoreWebView2* webview = nullptr;
  abi::EventRegistrationToken tok_nav_start{};
  abi::EventRegistrationToken tok_nav_done{};
  abi::EventRegistrationToken tok_web_msg{};
  bool has_tok_nav_start = false;
  bool has_tok_nav_done = false;
  bool has_tok_web_msg = false;
  bool init_started = false;
  bool ctrl_init_started = false;
  uint32_t expected_html_navs = 0u;
#endif
};

#if defined(_WIN32)
inline abi::ICoreWebView2* addref_webview_locked(WinWebViewSession& s) noexcept {
  if (s.webview != nullptr) s.webview->lpVtbl->AddRef(s.webview);
  return s.webview;
}

inline abi::ICoreWebView2Controller* addref_controller_locked(WinWebViewSession& s) noexcept {
  if (s.controller != nullptr) s.controller->lpVtbl->AddRef(s.controller);
  return s.controller;
}
#endif

class WinWebViewRegistry : public std::enable_shared_from_this<WinWebViewRegistry> {
 public:
  ~WinWebViewRegistry() { teardown_all(); }

  void set_sink(NvDirectEventSink sink) noexcept {
    std::lock_guard<std::mutex> lock(sink_mu_);
    sink_ = sink;
  }

  [[nodiscard]] NvDirectEventSink sink() const noexcept {
    std::lock_guard<std::mutex> lock(sink_mu_);
    return sink_;
  }

  void teardown_session(const std::shared_ptr<WinWebViewSession>& s) noexcept;

  void teardown_all() noexcept {
    evals_.close_all();
    for (auto& s : sessions_.take_all()) teardown_session(s);
  }

  nv::webview_cxx::SessionTable<WinWebViewSession> sessions_;
  nv::webview_cxx::EvalCancelTracker evals_;

 private:
  mutable std::mutex sink_mu_;
  NvDirectEventSink sink_{nullptr, nullptr};
};

#if defined(_WIN32)
void ensure_webview2_init(const std::shared_ptr<WinWebViewSession>& s) noexcept;
HRESULT execute_webview2_script(const std::shared_ptr<WinWebViewRegistry>& registry,
                                abi::ICoreWebView2* webview, uint64_t request_id,
                                std::string_view script);
#endif

}  // namespace nv::webview_windows

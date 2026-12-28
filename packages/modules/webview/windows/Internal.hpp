// Internal Win32 WebView2 session, dynamic loader, and registry definitions shared by
// `Host.cpp` and `Handlers.cpp`.
#pragma once

#include <nv/host/utf16.hpp>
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
#include <climits>
#include <cwchar>

[[nodiscard]] inline abi::CreateEnvWithOptionsFn get_webview2_create_env() noexcept {
  static const abi::CreateEnvWithOptionsFn kFn = []() noexcept -> abi::CreateEnvWithOptionsFn {
    HMODULE mod = ::LoadLibraryW(L"WebView2Loader.dll");
    if (mod == nullptr) return nullptr;
    FARPROC raw = ::GetProcAddress(mod, "CreateCoreWebView2EnvironmentWithOptions");
    if (raw == nullptr) {
      ::FreeLibrary(mod);
      return nullptr;
    }
    // Pin DLL for process lifetime so COM callbacks never self-unload inside Release().
    HMODULE pinned = nullptr;
    (void)::GetModuleHandleExW(
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
        reinterpret_cast<LPCWSTR>(raw), &pinned);
    abi::CreateEnvWithOptionsFn fn = nullptr;
    std::memcpy(&fn, &raw, sizeof(raw));
    return fn;
  }();
  return kFn;
}

[[nodiscard]] inline std::string wide_to_utf8(const wchar_t* ws) {
  if (ws == nullptr || ws[0] == L'\0') return {};
  const size_t wlen_sz = std::wcslen(ws);
  if (wlen_sz == 0u || wlen_sz > static_cast<size_t>(INT_MAX)) return {};
  const int wlen = static_cast<int>(wlen_sz);
  const int needed = ::WideCharToMultiByte(CP_UTF8, 0, ws, wlen, nullptr, 0, nullptr, nullptr);
  if (needed <= 0) return {};
  std::string out(static_cast<size_t>(needed), '\0');
  const int written =
      ::WideCharToMultiByte(CP_UTF8, 0, ws, wlen, out.data(), needed, nullptr, nullptr);
  if (written <= 0) return {};
  out.resize(static_cast<size_t>(written));
  return out;
}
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
  std::optional<nv::webview_cxx::Proxy> route;
  int width = 0;
  int height = 0;
  bool visible = false;
  void* host_hwnd = nullptr;
#if defined(_WIN32)
  struct HandlerTokens {
    abi::EventRegistrationToken nav_start{};
    abi::EventRegistrationToken nav_done{};
    abi::EventRegistrationToken web_msg{};
    abi::EventRegistrationToken frame_nav{};
    abi::EventRegistrationToken perm_req{};
    abi::EventRegistrationToken new_win{};
    abi::EventRegistrationToken web_res{};
    bool has_nav_start = false;
    bool has_nav_done = false;
    bool has_web_msg = false;
    bool has_frame_nav = false;
    bool has_perm_req = false;
    bool has_new_win = false;
    bool has_web_res = false;
    bool has_res_filter = false;
  };
  abi::ICoreWebView2Environment* env = nullptr;
  abi::ICoreWebView2Controller* controller = nullptr;
  abi::ICoreWebView2* webview = nullptr;
  int64_t proxy_registration = 0;
  HandlerTokens tokens{};
  bool init_started = false;
  bool ctrl_init_started = false;
  bool init_failed = false;
  bool using_partition_user_data = false;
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

template <typename Self, const GUID* kIid>
HRESULT STDMETHODCALLTYPE com_qi(Self* self, REFIID riid, void** ppv) {
  if (ppv == nullptr) return E_POINTER;
  if (IsEqualGUID(riid, IID_IUnknown) || IsEqualGUID(riid, *kIid)) {
    *ppv = self;
    ::InterlockedIncrement(&self->refs);
    return S_OK;
  }
  *ppv = nullptr;
  return E_NOINTERFACE;
}

template <typename Self>
ULONG STDMETHODCALLTYPE com_addref(Self* self) {
  return static_cast<ULONG>(::InterlockedIncrement(&self->refs));
}

template <typename Self>
ULONG STDMETHODCALLTYPE com_release(Self* self) {
  const ULONG rc = static_cast<ULONG>(::InterlockedDecrement(&self->refs));
  if (rc == 0u) delete self;
  return rc;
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
    nv::host::SessionRegistryOps::teardown_all(*this);
  }

  nv::webview_cxx::SessionTable<WinWebViewSession> sessions_;
  nv::webview_cxx::EvalCancelTracker evals_;

 private:
  mutable std::mutex sink_mu_;
  NvDirectEventSink sink_{nullptr, nullptr};
};

#if defined(_WIN32)
using HandlerTokens = WinWebViewSession::HandlerTokens;
void latch_init_failure(const std::shared_ptr<WinWebViewSession>& s, int32_t code,
                        std::string_view message) noexcept;
HandlerTokens attach_session_handlers(const std::shared_ptr<WinWebViewSession>& s,
                                      abi::ICoreWebView2* wv2) noexcept;
void detach_session_handlers(abi::ICoreWebView2* wv2, const HandlerTokens& tokens) noexcept;
void ensure_webview2_init(const std::shared_ptr<WinWebViewSession>& s) noexcept;
HRESULT execute_webview2_script(const std::shared_ptr<WinWebViewRegistry>& registry,
                                abi::ICoreWebView2* webview, uint64_t request_id,
                                std::string_view script);
#endif

}  // namespace nv::webview_windows

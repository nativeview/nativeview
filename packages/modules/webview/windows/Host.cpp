// Real Win32 WebView2 Direct-FFI host (`0x001B`, `surface_scoped = true`) dynamically loading
// `WebView2Loader.dll` with self-contained COM vtables, strict refcounting, and deferred token
// revocation. On non-Win32 or when `WebView2Loader.dll` is unavailable, honestly reports
// `capabilities().supported == false` and returns `NV_MOD_UNSUPPORTED`.
#include "Internal.hpp"

#if defined(_WIN32)
#include "Isolation.hpp"
#endif

#include <nv/webview/validation.hpp>

#include <string>
#include <utility>

namespace nv::webview_windows {

namespace hy = nv::hybrid;
namespace wv = nv::webview_cxx;

void WinWebViewRegistry::teardown_session(const std::shared_ptr<WinWebViewSession>& s) noexcept {
  if (!s) return;
  s->closed.store(true, std::memory_order_release);
  evals_.cancel_for_session(s->session_id);
#if defined(_WIN32)
  abi::ICoreWebView2* wv2 = nullptr;
  abi::ICoreWebView2Controller* ctrl = nullptr;
  abi::ICoreWebView2Environment* env = nullptr;
  abi::EventRegistrationToken tok_start{};
  abi::EventRegistrationToken tok_done{};
  abi::EventRegistrationToken tok_msg{};
  bool has_start = false;
  bool has_done = false;
  bool has_msg = false;
  bool is_ephemeral = false;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    wv2 = std::exchange(s->webview, nullptr);
    ctrl = std::exchange(s->controller, nullptr);
    env = std::exchange(s->env, nullptr);
    tok_start = s->tok_nav_start;
    tok_done = s->tok_nav_done;
    tok_msg = s->tok_web_msg;
    has_start = std::exchange(s->has_tok_nav_start, false);
    has_done = std::exchange(s->has_tok_nav_done, false);
    has_msg = std::exchange(s->has_tok_web_msg, false);
    is_ephemeral = s->ephemeral;
    s->host_hwnd = nullptr;
    s->attached = false;
  }
  if (wv2 != nullptr) {
    if (has_start) (void)wv2->lpVtbl->remove_NavigationStarting(wv2, tok_start);
    if (has_done) (void)wv2->lpVtbl->remove_NavigationCompleted(wv2, tok_done);
    if (has_msg) (void)wv2->lpVtbl->remove_WebMessageReceived(wv2, tok_msg);
    if (is_ephemeral) isolation::delete_ephemeral_profile(wv2);
    wv2->lpVtbl->Release(wv2);
  }
  if (ctrl != nullptr) {
    (void)ctrl->lpVtbl->Close(ctrl);
    ctrl->lpVtbl->Release(ctrl);
  }
  if (env != nullptr) {
    env->lpVtbl->Release(env);
  }
#else
  std::lock_guard<std::mutex> lock(s->mu);
  s->host_hwnd = nullptr;
  s->attached = false;
#endif
}

std::shared_ptr<WinWebViewRegistry> shared_registry() {
  static auto* const kShared = new std::shared_ptr<WinWebViewRegistry>(
      std::make_shared<WinWebViewRegistry>());
  return *kShared;
}

std::shared_ptr<WinWebViewRegistry> create_isolated_registry() {
  return std::make_shared<WinWebViewRegistry>();
}

bool attach_session_hwnd(const std::shared_ptr<WinWebViewRegistry>& registry, uint32_t session_id,
                         void* host_hwnd, int width, int height, bool visible) noexcept {
  if (!registry || session_id == 0u || host_hwnd == nullptr) return false;
  auto s = registry->sessions_.find_any(session_id);
  if (!s) return false;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    s->host_hwnd = host_hwnd;
    s->width = width;
    s->height = height;
    s->visible = visible;
    s->attached = true;
  }
#if defined(_WIN32)
  ensure_webview2_init(s);
#endif
  return true;
}

void update_session_bounds(const std::shared_ptr<WinWebViewRegistry>& registry, uint32_t session_id,
                           int width, int height, bool visible) noexcept {
  if (!registry || session_id == 0u) return;
  auto s = registry->sessions_.find_any(session_id);
  if (!s) return;
#if defined(_WIN32)
  abi::ICoreWebView2Controller* ctrl = nullptr;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    s->width = width;
    s->height = height;
    s->visible = visible;
    ctrl = addref_controller_locked(*s);
  }
  if (ctrl != nullptr) {
    RECT bounds{0, 0, width, height};
    (void)ctrl->lpVtbl->put_Bounds(ctrl, bounds);
    (void)ctrl->lpVtbl->NotifyParentWindowPositionChanged(ctrl);
    (void)ctrl->lpVtbl->put_IsVisible(ctrl, visible ? TRUE : FALSE);
    ctrl->lpVtbl->Release(ctrl);
  }
#else
  std::lock_guard<std::mutex> lock(s->mu);
  s->width = width;
  s->height = height;
  s->visible = visible;
#endif
}

void detach_session_hwnd(const std::shared_ptr<WinWebViewRegistry>& registry, uint32_t session_id,
                         void* host_hwnd) noexcept {
  if (!registry || session_id == 0u) return;
  auto s = registry->sessions_.find_any(session_id);
  if (!s) return;
#if defined(_WIN32)
  abi::ICoreWebView2Controller* ctrl = nullptr;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    if (host_hwnd == nullptr || s->host_hwnd == host_hwnd) {
      ctrl = addref_controller_locked(*s);
      s->host_hwnd = nullptr;
      s->attached = false;
    }
  }
  if (ctrl != nullptr) {
    (void)ctrl->lpVtbl->put_IsVisible(ctrl, FALSE);
    ctrl->lpVtbl->Release(ctrl);
  }
#else
  std::lock_guard<std::mutex> lock(s->mu);
  if (host_hwnd == nullptr || s->host_hwnd == host_hwnd) {
    s->host_hwnd = nullptr;
    s->attached = false;
  }
#endif
}

size_t registry_session_count(const std::shared_ptr<WinWebViewRegistry>& registry) noexcept {
  return registry ? registry->sessions_.count() : 0u;
}

WinWebViewHost::WinWebViewHost() : WinWebViewHost(shared_registry()) {}

WinWebViewHost::WinWebViewHost(std::shared_ptr<WinWebViewRegistry> registry)
    : registry_(registry ? std::move(registry) : create_isolated_registry()) {}

WinWebViewHost::~WinWebViewHost() { set_event_sink(NvDirectEventSink{nullptr, nullptr}); }

void WinWebViewHost::set_event_sink(NvDirectEventSink sink) noexcept {
  if (registry_) registry_->set_sink(sink);
}

hy::WebViewCapabilities WinWebViewHost::capabilities(NvSurfaceToken) {
#if defined(_WIN32)
  if (get_webview2_create_env() != nullptr) {
    return wv::make_supported_capabilities();
  }
#endif
  return wv::make_unsupported_capabilities();
}

uint32_t WinWebViewHost::createSession(NvSurfaceToken surface, const hy::WebViewConfig& config) {
  const std::string initial_url = wv::validate_config_or_throw(config);
#if defined(_WIN32)
  if (get_webview2_create_env() == nullptr) {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED,
                                "WebView2Loader.dll is not available on this host");
  }
  auto s = std::make_shared<WinWebViewSession>();
  s->registry = registry_;
  s->allows_back_forward = config.allowsBackForward;
  s->javascript_enabled = config.javascriptEnabled;
  s->ephemeral = config.ephemeral;
  s->last_url = initial_url;
  s->user_agent = config.userAgent;
  s->data_partition = config.dataPartition;
  return registry_->sessions_.insert(surface, std::move(s));
#else
  (void)surface;
  (void)initial_url;
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED,
                              "WebView2Loader.dll is only available on Windows");
#endif
}

void WinWebViewHost::closeSession(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.take_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  registry_->teardown_session(s);
}

void WinWebViewHost::navigate(NvSurfaceToken surface, uint32_t sessionId, std::string_view url) {
  const std::string clean = wv::validate_url_or_throw(url);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(_WIN32)
  abi::ICoreWebView2* wv2 = nullptr;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    s->last_url = clean;
    s->has_pending_html = false;
    s->pending_html.clear();
    s->expected_html_navs = 0u;
    wv2 = addref_webview_locked(*s);
  }
  if (wv2 != nullptr) {
    const std::wstring wurl = utf8_to_wide(clean);
    (void)wv2->lpVtbl->Navigate(wv2, wurl.c_str());
    wv2->lpVtbl->Release(wv2);
  }
#else
  std::lock_guard<std::mutex> lock(s->mu);
  s->last_url = clean;
  s->has_pending_html = false;
  s->pending_html.clear();
#endif
}

void WinWebViewHost::loadHtml(NvSurfaceToken surface, uint32_t sessionId, std::string_view html,
                              const std::optional<std::string>& baseUrl) {
  const auto clean_base = wv::validate_base_url_or_throw(baseUrl);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(_WIN32)
  abi::ICoreWebView2* wv2 = nullptr;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    s->last_url = clean_base.value_or("about:blank");
    wv2 = addref_webview_locked(*s);
    if (wv2 == nullptr) {
      s->has_pending_html = true;
      s->pending_html.assign(html.data(), html.size());
    }
  }
  if (wv2 != nullptr) {
    const std::wstring whtml = utf8_to_wide(html);
    {
      std::lock_guard<std::mutex> lock(s->mu);
      s->expected_html_navs = 1u;
    }
    const HRESULT nhr = wv2->lpVtbl->NavigateToString(wv2, whtml.c_str());
    if (FAILED(nhr)) {
      std::lock_guard<std::mutex> lock(s->mu);
      s->expected_html_navs = 0u;
    }
    wv2->lpVtbl->Release(wv2);
  }
#else
  (void)html;
  std::lock_guard<std::mutex> lock(s->mu);
  s->last_url = clean_base.value_or("about:blank");
#endif
}

void WinWebViewHost::reload(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(_WIN32)
  abi::ICoreWebView2* wv2 = nullptr;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    wv2 = addref_webview_locked(*s);
  }
  if (wv2 != nullptr) {
    (void)wv2->lpVtbl->Reload(wv2);
    wv2->lpVtbl->Release(wv2);
  }
#endif
}

void WinWebViewHost::stopLoading(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(_WIN32)
  abi::ICoreWebView2* wv2 = nullptr;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    s->is_loading = false;
    s->expected_html_navs = 0u;
    wv2 = addref_webview_locked(*s);
  }
  if (wv2 != nullptr) {
    (void)wv2->lpVtbl->Stop(wv2);
    wv2->lpVtbl->Release(wv2);
  }
#endif
}

void WinWebViewHost::goBack(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(_WIN32)
  abi::ICoreWebView2* wv2 = nullptr;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    if (!s->allows_back_forward) {
      throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "back/forward navigation disabled");
    }
    wv2 = addref_webview_locked(*s);
  }
  if (wv2 != nullptr) {
    BOOL can = FALSE;
    if (SUCCEEDED(wv2->lpVtbl->get_CanGoBack(wv2, &can)) && can != FALSE) {
      (void)wv2->lpVtbl->GoBack(wv2);
    }
    wv2->lpVtbl->Release(wv2);
  }
#else
  std::lock_guard<std::mutex> lock(s->mu);
  if (!s->allows_back_forward) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "back/forward navigation disabled");
  }
#endif
}

void WinWebViewHost::goForward(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(_WIN32)
  abi::ICoreWebView2* wv2 = nullptr;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    if (!s->allows_back_forward) {
      throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "back/forward navigation disabled");
    }
    wv2 = addref_webview_locked(*s);
  }
  if (wv2 != nullptr) {
    BOOL can = FALSE;
    if (SUCCEEDED(wv2->lpVtbl->get_CanGoForward(wv2, &can)) && can != FALSE) {
      (void)wv2->lpVtbl->GoForward(wv2);
    }
    wv2->lpVtbl->Release(wv2);
  }
#else
  std::lock_guard<std::mutex> lock(s->mu);
  if (!s->allows_back_forward) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "back/forward navigation disabled");
  }
#endif
}

void WinWebViewHost::setAllowsBackForward(NvSurfaceToken surface, uint32_t sessionId,
                                          bool enabled) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  std::lock_guard<std::mutex> lock(s->mu);
  s->allows_back_forward = enabled;
}

hy::WebViewNavigationState WinWebViewHost::navigationState(NvSurfaceToken surface,
                                                           uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  hy::WebViewNavigationState st{};
  bool allows_bf = false;
#if defined(_WIN32)
  abi::ICoreWebView2* wv2 = nullptr;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    st.progressBps = s->progress_bps;
    st.isLoading = s->is_loading;
    st.attached = s->attached;
    allows_bf = s->allows_back_forward;
    wv2 = addref_webview_locked(*s);
  }
  if (wv2 != nullptr) {
    BOOL back = FALSE;
    BOOL fwd = FALSE;
    (void)wv2->lpVtbl->get_CanGoBack(wv2, &back);
    (void)wv2->lpVtbl->get_CanGoForward(wv2, &fwd);
    st.canGoBack = allows_bf && (back != FALSE);
    st.canGoForward = allows_bf && (fwd != FALSE);
    wv2->lpVtbl->Release(wv2);
  }
#else
  (void)allows_bf;
  std::lock_guard<std::mutex> lock(s->mu);
  st.progressBps = s->progress_bps;
  st.isLoading = s->is_loading;
  st.attached = s->attached;
#endif
  return st;
}

std::string WinWebViewHost::currentUrl(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  std::string fallback;
#if defined(_WIN32)
  abi::ICoreWebView2* wv2 = nullptr;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    fallback = s->last_url;
    wv2 = addref_webview_locked(*s);
  }
  if (wv2 != nullptr) {
    LPWSTR src = nullptr;
    if (SUCCEEDED(wv2->lpVtbl->get_Source(wv2, &src)) && src != nullptr) {
      std::string live = wide_to_utf8(src);
      ::CoTaskMemFree(src);
      wv2->lpVtbl->Release(wv2);
      if (!live.empty()) return live;
      return fallback;
    }
    wv2->lpVtbl->Release(wv2);
  }
#else
  std::lock_guard<std::mutex> lock(s->mu);
  fallback = s->last_url;
#endif
  return fallback;
}

void WinWebViewHost::postMessage(NvSurfaceToken surface, uint32_t sessionId,
                                 std::string_view message) {
  wv::validate_message_or_throw(message);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(_WIN32)
  abi::ICoreWebView2* wv2 = nullptr;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    if (!s->javascript_enabled) {
      throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "JavaScript is disabled");
    }
    wv2 = addref_webview_locked(*s);
  }
  if (wv2 != nullptr) {
    const std::wstring wmsg = utf8_to_wide(message);
    (void)wv2->lpVtbl->PostWebMessageAsString(wv2, wmsg.c_str());
    wv2->lpVtbl->Release(wv2);
  }
#else
  std::lock_guard<std::mutex> lock(s->mu);
  if (!s->javascript_enabled) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "JavaScript is disabled");
  }
#endif
}

void WinWebViewHost::evaluateScript(NvSurfaceToken surface, uint64_t request_id,
                                    uint32_t sessionId, std::string_view script,
                                    std::function<void(int32_t, std::string)> on_done) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) {
    if (on_done) on_done(NV_MOD_NOT_FOUND, {});
    return;
  }
#if defined(_WIN32)
  abi::ICoreWebView2* wv2 = nullptr;
  bool js_enabled = false;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    js_enabled = s->javascript_enabled;
    wv2 = addref_webview_locked(*s);
  }
  if (!js_enabled) {
    if (wv2 != nullptr) wv2->lpVtbl->Release(wv2);
    if (on_done) on_done(NV_MOD_PERMISSION_DENIED, {});
    return;
  }
  if (wv2 == nullptr) {
    if (on_done) on_done(NV_MOD_INTERNAL_ERROR, {});
    return;
  }
  if (!registry_->evals_.register_eval(request_id, sessionId, std::move(on_done))) {
    wv2->lpVtbl->Release(wv2);
    return;
  }
  const HRESULT hr = execute_webview2_script(registry_, wv2, request_id, script);
  wv2->lpVtbl->Release(wv2);
  if (FAILED(hr)) {
    (void)registry_->evals_.complete(request_id, NV_MOD_INTERNAL_ERROR, {});
  }
#else
  (void)request_id;
  (void)script;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    if (!s->javascript_enabled) {
      if (on_done) on_done(NV_MOD_PERMISSION_DENIED, {});
      return;
    }
  }
  if (on_done) on_done(NV_MOD_UNSUPPORTED, {});
#endif
}

void WinWebViewHost::onSurfaceTeardown(NvSurfaceToken surface) noexcept {
  if (!registry_) return;
  for (auto& s : registry_->sessions_.take_by_surface(surface)) {
    registry_->teardown_session(s);
  }
}

void WinWebViewHost::cancel(NvSurfaceToken, uint64_t request_id) {
  if (registry_) registry_->evals_.cancel(request_id);
}

}  // namespace nv::webview_windows

// Real Win32 WebView2 Direct-FFI host (`0x001B`, `surface_scoped = true`) dynamically loading
// `WebView2Loader.dll` with self-contained COM vtables, strict refcounting, and deferred token
// revocation. On non-Win32 or when `WebView2Loader.dll` is unavailable, honestly reports
// `capabilities().supported == false` and returns `NV_MOD_UNSUPPORTED`.
#include "Internal.hpp"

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
  if (s->webview != nullptr) {
    if (s->has_tok_nav_start) {
      (void)s->webview->lpVtbl->remove_NavigationStarting(s->webview, s->tok_nav_start);
      s->has_tok_nav_start = false;
    }
    if (s->has_tok_nav_done) {
      (void)s->webview->lpVtbl->remove_NavigationCompleted(s->webview, s->tok_nav_done);
      s->has_tok_nav_done = false;
    }
    if (s->has_tok_web_msg) {
      (void)s->webview->lpVtbl->remove_WebMessageReceived(s->webview, s->tok_web_msg);
      s->has_tok_web_msg = false;
    }
    s->webview->lpVtbl->Release(s->webview);
    s->webview = nullptr;
  }
  if (s->controller != nullptr) {
    (void)s->controller->lpVtbl->Close(s->controller);
    s->controller->lpVtbl->Release(s->controller);
    s->controller = nullptr;
  }
  if (s->env != nullptr) {
    s->env->lpVtbl->Release(s->env);
    s->env = nullptr;
  }
  release_loader(s->loader);
  s->loader = nullptr;
#endif
  s->host_hwnd = nullptr;
  s->attached = false;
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
  s->host_hwnd = host_hwnd;
  s->width = width;
  s->height = height;
  s->visible = visible;
  s->attached = true;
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
  s->width = width;
  s->height = height;
  s->visible = visible;
#if defined(_WIN32)
  if (s->controller != nullptr) {
    RECT bounds{0, 0, width, height};
    (void)s->controller->lpVtbl->put_Bounds(s->controller, bounds);
    (void)s->controller->lpVtbl->put_IsVisible(s->controller, visible ? TRUE : FALSE);
  }
#endif
}

void detach_session_hwnd(const std::shared_ptr<WinWebViewRegistry>& registry, uint32_t session_id,
                         void* host_hwnd) noexcept {
  if (!registry || session_id == 0u) return;
  auto s = registry->sessions_.find_any(session_id);
  if (!s) return;
  if (host_hwnd == nullptr || s->host_hwnd == host_hwnd) {
#if defined(_WIN32)
    if (s->controller != nullptr) {
      (void)s->controller->lpVtbl->put_IsVisible(s->controller, FALSE);
    }
#endif
    s->host_hwnd = nullptr;
    s->attached = false;
  }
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
  if (LoaderRef* loader = acquire_webview2_loader(); loader != nullptr) {
    release_loader(loader);
    return wv::make_supported_capabilities();
  }
#endif
  return wv::make_unsupported_capabilities();
}

uint32_t WinWebViewHost::createSession(NvSurfaceToken surface, const hy::WebViewConfig& config) {
  const std::string initial_url = wv::validate_config_or_throw(config);
#if defined(_WIN32)
  LoaderRef* loader = acquire_webview2_loader();
  if (loader == nullptr) {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED,
                                "WebView2Loader.dll is not available on this host");
  }
  auto s = std::make_shared<WinWebViewSession>();
  s->registry = registry_;
  s->loader = loader;
  s->allows_back_forward = config.allowsBackForward;
  s->javascript_enabled = config.javascriptEnabled;
  s->last_url = initial_url;
  s->user_agent = config.userAgent;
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
  s->last_url = clean;
  s->has_pending_html = false;
  s->pending_html.clear();
#if defined(_WIN32)
  if (s->webview != nullptr) {
    const std::wstring wurl = utf8_to_wide(clean);
    (void)s->webview->lpVtbl->Navigate(s->webview, wurl.c_str());
  }
#endif
}

void WinWebViewHost::loadHtml(NvSurfaceToken surface, uint32_t sessionId, std::string_view html,
                              const std::optional<std::string>& baseUrl) {
  const auto clean_base = wv::validate_base_url_or_throw(baseUrl);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  s->last_url = clean_base.value_or("about:blank");
#if defined(_WIN32)
  if (s->webview != nullptr) {
    const std::wstring whtml = utf8_to_wide(html);
    (void)s->webview->lpVtbl->NavigateToString(s->webview, whtml.c_str());
  } else {
    s->has_pending_html = true;
    s->pending_html.assign(html.data(), html.size());
  }
#else
  (void)html;
#endif
}

void WinWebViewHost::reload(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(_WIN32)
  if (s->webview != nullptr) (void)s->webview->lpVtbl->Reload(s->webview);
#endif
}

void WinWebViewHost::stopLoading(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(_WIN32)
  if (s->webview != nullptr) (void)s->webview->lpVtbl->Stop(s->webview);
  s->is_loading = false;
#endif
}

void WinWebViewHost::goBack(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  if (!s->allows_back_forward) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "back/forward navigation disabled");
  }
#if defined(_WIN32)
  if (s->webview != nullptr) {
    BOOL can = FALSE;
    if (SUCCEEDED(s->webview->lpVtbl->get_CanGoBack(s->webview, &can)) && can != FALSE) {
      (void)s->webview->lpVtbl->GoBack(s->webview);
    }
  }
#endif
}

void WinWebViewHost::goForward(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  if (!s->allows_back_forward) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "back/forward navigation disabled");
  }
#if defined(_WIN32)
  if (s->webview != nullptr) {
    BOOL can = FALSE;
    if (SUCCEEDED(s->webview->lpVtbl->get_CanGoForward(s->webview, &can)) && can != FALSE) {
      (void)s->webview->lpVtbl->GoForward(s->webview);
    }
  }
#endif
}

void WinWebViewHost::setAllowsBackForward(NvSurfaceToken surface, uint32_t sessionId,
                                          bool enabled) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  s->allows_back_forward = enabled;
}

hy::WebViewNavigationState WinWebViewHost::navigationState(NvSurfaceToken surface,
                                                           uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  hy::WebViewNavigationState st{};
  st.progressBps = s->progress_bps;
  st.isLoading = s->is_loading;
  st.attached = s->attached;
#if defined(_WIN32)
  if (s->webview != nullptr) {
    BOOL back = FALSE;
    BOOL fwd = FALSE;
    (void)s->webview->lpVtbl->get_CanGoBack(s->webview, &back);
    (void)s->webview->lpVtbl->get_CanGoForward(s->webview, &fwd);
    st.canGoBack = s->allows_back_forward && (back != FALSE);
    st.canGoForward = s->allows_back_forward && (fwd != FALSE);
  }
#endif
  return st;
}

std::string WinWebViewHost::currentUrl(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
#if defined(_WIN32)
  if (s->webview != nullptr) {
    LPWSTR src = nullptr;
    if (SUCCEEDED(s->webview->lpVtbl->get_Source(s->webview, &src)) && src != nullptr) {
      std::string live = wide_to_utf8(src);
      ::CoTaskMemFree(src);
      if (!live.empty()) return live;
    }
  }
#endif
  return s->last_url;
}

void WinWebViewHost::postMessage(NvSurfaceToken surface, uint32_t sessionId,
                                 std::string_view message) {
  wv::validate_message_or_throw(message);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "WebView session not found");
  if (!s->javascript_enabled) {
    throw nv::host::DirectError(NV_MOD_PERMISSION_DENIED, "JavaScript is disabled");
  }
#if defined(_WIN32)
  if (s->webview != nullptr) {
    const std::wstring wmsg = utf8_to_wide(message);
    (void)s->webview->lpVtbl->PostWebMessageAsString(s->webview, wmsg.c_str());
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
  if (!s->javascript_enabled) {
    if (on_done) on_done(NV_MOD_PERMISSION_DENIED, {});
    return;
  }
#if defined(_WIN32)
  if (s->webview == nullptr) {
    if (on_done) on_done(NV_MOD_INTERNAL_ERROR, {});
    return;
  }
  if (!registry_->evals_.register_eval(request_id, sessionId, std::move(on_done))) return;
  if (FAILED(execute_webview2_script(registry_, s->webview, request_id, script))) {
    (void)registry_->evals_.complete(request_id, NV_MOD_INTERNAL_ERROR, {});
  }
#else
  (void)request_id;
  (void)script;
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

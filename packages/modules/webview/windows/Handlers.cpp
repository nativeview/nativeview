// Win32 WebView2 COM completion & event handler implementations with strict refcounting.
#include "Internal.hpp"

#include <nv/webview/validation.hpp>

#if defined(_WIN32)

namespace nv::webview_windows {

namespace hy = nv::hybrid;
namespace wv = nv::webview_cxx;

LoaderRef* acquire_webview2_loader() noexcept {
  HMODULE mod = ::LoadLibraryW(L"WebView2Loader.dll");
  if (mod == nullptr) return nullptr;
  FARPROC raw = ::GetProcAddress(mod, "CreateCoreWebView2EnvironmentWithOptions");
  if (raw == nullptr) {
    ::FreeLibrary(mod);
    return nullptr;
  }
  auto* ref = new LoaderRef{};
  ref->mod = mod;
  std::memcpy(&ref->create_env, &raw, sizeof(raw));
  return ref;
}

void addref_loader(LoaderRef* ref) noexcept {
  if (ref != nullptr) ::InterlockedIncrement(&ref->refs);
}

void release_loader(LoaderRef* ref) noexcept {
  if (ref == nullptr) return;
  if (::InterlockedDecrement(&ref->refs) == 0) {
    if (ref->mod != nullptr) ::FreeLibrary(ref->mod);
    delete ref;
  }
}

std::wstring utf8_to_wide(std::string_view s) {
  if (s.empty()) return {};
  const int needed =
      ::MultiByteToWideChar(CP_UTF8, 0, s.data(), static_cast<int>(s.size()), nullptr, 0);
  if (needed <= 0) return {};
  std::wstring out(static_cast<size_t>(needed), L'\0');
  (void)::MultiByteToWideChar(CP_UTF8, 0, s.data(), static_cast<int>(s.size()), out.data(), needed);
  return out;
}

std::string wide_to_utf8(const wchar_t* ws) {
  if (ws == nullptr || ws[0] == L'\0') return {};
  const int needed = ::WideCharToMultiByte(CP_UTF8, 0, ws, -1, nullptr, 0, nullptr, nullptr);
  if (needed <= 1) return {};
  std::string out(static_cast<size_t>(needed - 1), '\0');
  (void)::WideCharToMultiByte(CP_UTF8, 0, ws, -1, out.data(), needed - 1, nullptr, nullptr);
  return out;
}

namespace {

struct NavStartingHandler;
struct NavStartingVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NavStartingHandler*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NavStartingHandler*);
  ULONG(STDMETHODCALLTYPE* Release)(NavStartingHandler*);
  HRESULT(STDMETHODCALLTYPE* Invoke)(NavStartingHandler*, abi::ICoreWebView2*,
                                     abi::ICoreWebView2NavStartingArgs*);
};
struct NavStartingHandler {
  const NavStartingVtbl* lpVtbl;
  LONG refs;
  std::weak_ptr<WinWebViewSession> session;
};

HRESULT STDMETHODCALLTYPE nav_start_qi(NavStartingHandler* self, REFIID riid, void** ppv) {
  if (ppv == nullptr) return E_POINTER;
  if (IsEqualGUID(riid, IID_IUnknown) || IsEqualGUID(riid, abi::kIidNavStartingHandler)) {
    *ppv = self;
    ::InterlockedIncrement(&self->refs);
    return S_OK;
  }
  *ppv = nullptr;
  return E_NOINTERFACE;
}
ULONG STDMETHODCALLTYPE nav_start_addref(NavStartingHandler* self) {
  return static_cast<ULONG>(::InterlockedIncrement(&self->refs));
}
ULONG STDMETHODCALLTYPE nav_start_release(NavStartingHandler* self) {
  const ULONG rc = static_cast<ULONG>(::InterlockedDecrement(&self->refs));
  if (rc == 0u) delete self;
  return rc;
}
HRESULT STDMETHODCALLTYPE nav_start_invoke(NavStartingHandler* self, abi::ICoreWebView2*,
                                           abi::ICoreWebView2NavStartingArgs* args) {
  auto s = self->session.lock();
  if (!s || s->closed.load(std::memory_order_acquire) || args == nullptr) return S_OK;
  LPWSTR raw_uri = nullptr;
  std::string url;
  if (SUCCEEDED(args->lpVtbl->get_Uri(args, &raw_uri)) && raw_uri != nullptr) {
    url = wide_to_utf8(raw_uri);
    ::CoTaskMemFree(raw_uri);
  }
  if (!wv::is_safe_url(url)) {
    (void)args->lpVtbl->put_Cancel(args, TRUE);
    return S_OK;
  }
  s->is_loading = true;
  s->progress_bps = 1000u;
  s->last_url = url;
  if (auto reg = s->registry.lock()) {
    const NvDirectEventSink sink = reg->sink();
    if (sink.emit_fn != nullptr && s->owner.surface_id != 0u) {
      (void)hy::WebViewHostRegistration::pushLoadStart(sink, s->owner, s->session_id, url);
    }
  }
  return S_OK;
}
constexpr NavStartingVtbl kNavStartingVtbl = {nav_start_qi, nav_start_addref, nav_start_release,
                                              nav_start_invoke};

struct NavCompletedHandler;
struct NavCompletedVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NavCompletedHandler*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NavCompletedHandler*);
  ULONG(STDMETHODCALLTYPE* Release)(NavCompletedHandler*);
  HRESULT(STDMETHODCALLTYPE* Invoke)(NavCompletedHandler*, abi::ICoreWebView2*,
                                     abi::ICoreWebView2NavCompletedArgs*);
};
struct NavCompletedHandler {
  const NavCompletedVtbl* lpVtbl;
  LONG refs;
  std::weak_ptr<WinWebViewSession> session;
};

HRESULT STDMETHODCALLTYPE nav_done_qi(NavCompletedHandler* self, REFIID riid, void** ppv) {
  if (ppv == nullptr) return E_POINTER;
  if (IsEqualGUID(riid, IID_IUnknown) || IsEqualGUID(riid, abi::kIidNavCompletedHandler)) {
    *ppv = self;
    ::InterlockedIncrement(&self->refs);
    return S_OK;
  }
  *ppv = nullptr;
  return E_NOINTERFACE;
}
ULONG STDMETHODCALLTYPE nav_done_addref(NavCompletedHandler* self) {
  return static_cast<ULONG>(::InterlockedIncrement(&self->refs));
}
ULONG STDMETHODCALLTYPE nav_done_release(NavCompletedHandler* self) {
  const ULONG rc = static_cast<ULONG>(::InterlockedDecrement(&self->refs));
  if (rc == 0u) delete self;
  return rc;
}
HRESULT STDMETHODCALLTYPE nav_done_invoke(NavCompletedHandler* self, abi::ICoreWebView2* sender,
                                          abi::ICoreWebView2NavCompletedArgs* args) {
  auto s = self->session.lock();
  if (!s || s->closed.load(std::memory_order_acquire) || args == nullptr) return S_OK;
  BOOL ok = FALSE;
  int err_status = 0;
  (void)args->lpVtbl->get_IsSuccess(args, &ok);
  (void)args->lpVtbl->get_WebErrorStatus(args, &err_status);
  s->is_loading = false;
  s->progress_bps = ok ? 10000u : 0u;
  if (sender != nullptr) {
    LPWSTR src = nullptr;
    if (SUCCEEDED(sender->lpVtbl->get_Source(sender, &src)) && src != nullptr) {
      const std::string live = wide_to_utf8(src);
      if (!live.empty()) s->last_url = live;
      ::CoTaskMemFree(src);
    }
  }
  if (auto reg = s->registry.lock()) {
    const NvDirectEventSink sink = reg->sink();
    if (sink.emit_fn != nullptr && s->owner.surface_id != 0u) {
      if (ok) {
        BOOL back = FALSE;
        BOOL fwd = FALSE;
        if (sender != nullptr) {
          (void)sender->lpVtbl->get_CanGoBack(sender, &back);
          (void)sender->lpVtbl->get_CanGoForward(sender, &fwd);
        }
        (void)hy::WebViewHostRegistration::pushLoadEnd(
            sink, s->owner, s->session_id, s->last_url, s->allows_back_forward && (back != FALSE),
            s->allows_back_forward && (fwd != FALSE));
      } else {
        (void)hy::WebViewHostRegistration::pushError(sink, s->owner, s->session_id, err_status,
                                                     "WebView2 navigation failed");
      }
    }
  }
  return S_OK;
}
constexpr NavCompletedVtbl kNavCompletedVtbl = {nav_done_qi, nav_done_addref, nav_done_release,
                                                nav_done_invoke};

struct WebMessageHandler;
struct WebMessageVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(WebMessageHandler*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(WebMessageHandler*);
  ULONG(STDMETHODCALLTYPE* Release)(WebMessageHandler*);
  HRESULT(STDMETHODCALLTYPE* Invoke)(WebMessageHandler*, abi::ICoreWebView2*,
                                     abi::ICoreWebView2WebMessageArgs*);
};
struct WebMessageHandler {
  const WebMessageVtbl* lpVtbl;
  LONG refs;
  std::weak_ptr<WinWebViewSession> session;
};

HRESULT STDMETHODCALLTYPE web_msg_qi(WebMessageHandler* self, REFIID riid, void** ppv) {
  if (ppv == nullptr) return E_POINTER;
  if (IsEqualGUID(riid, IID_IUnknown) || IsEqualGUID(riid, abi::kIidWebMessageHandler)) {
    *ppv = self;
    ::InterlockedIncrement(&self->refs);
    return S_OK;
  }
  *ppv = nullptr;
  return E_NOINTERFACE;
}
ULONG STDMETHODCALLTYPE web_msg_addref(WebMessageHandler* self) {
  return static_cast<ULONG>(::InterlockedIncrement(&self->refs));
}
ULONG STDMETHODCALLTYPE web_msg_release(WebMessageHandler* self) {
  const ULONG rc = static_cast<ULONG>(::InterlockedDecrement(&self->refs));
  if (rc == 0u) delete self;
  return rc;
}
HRESULT STDMETHODCALLTYPE web_msg_invoke(WebMessageHandler* self, abi::ICoreWebView2*,
                                         abi::ICoreWebView2WebMessageArgs* args) {
  auto s = self->session.lock();
  if (!s || s->closed.load(std::memory_order_acquire) || args == nullptr) return S_OK;
  LPWSTR raw = nullptr;
  if (FAILED(args->lpVtbl->TryGetWebMessageAsString(args, &raw)) || raw == nullptr) {
    (void)args->lpVtbl->get_WebMessageAsJson(args, &raw);
  }
  if (raw == nullptr) return S_OK;
  const std::string utf8 = wide_to_utf8(raw);
  ::CoTaskMemFree(raw);
  if (auto reg = s->registry.lock()) {
    const NvDirectEventSink sink = reg->sink();
    if (sink.emit_fn != nullptr && s->owner.surface_id != 0u) {
      const std::string_view bounded = wv::clamp_message_body(utf8);
      (void)hy::WebViewHostRegistration::pushMessage(sink, s->owner, s->session_id, bounded);
    }
  }
  return S_OK;
}
constexpr WebMessageVtbl kWebMessageVtbl = {web_msg_qi, web_msg_addref, web_msg_release,
                                            web_msg_invoke};

struct ExecScriptHandler;
struct ExecScriptVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(ExecScriptHandler*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(ExecScriptHandler*);
  ULONG(STDMETHODCALLTYPE* Release)(ExecScriptHandler*);
  HRESULT(STDMETHODCALLTYPE* Invoke)(ExecScriptHandler*, HRESULT, LPCWSTR);
};
struct ExecScriptHandler {
  const ExecScriptVtbl* lpVtbl;
  LONG refs;
  std::weak_ptr<WinWebViewRegistry> registry;
  uint64_t request_id = 0u;
};

HRESULT STDMETHODCALLTYPE exec_qi(ExecScriptHandler* self, REFIID riid, void** ppv) {
  if (ppv == nullptr) return E_POINTER;
  if (IsEqualGUID(riid, IID_IUnknown) || IsEqualGUID(riid, abi::kIidExecuteScriptHandler)) {
    *ppv = self;
    ::InterlockedIncrement(&self->refs);
    return S_OK;
  }
  *ppv = nullptr;
  return E_NOINTERFACE;
}
ULONG STDMETHODCALLTYPE exec_addref(ExecScriptHandler* self) {
  return static_cast<ULONG>(::InterlockedIncrement(&self->refs));
}
ULONG STDMETHODCALLTYPE exec_release(ExecScriptHandler* self) {
  const ULONG rc = static_cast<ULONG>(::InterlockedDecrement(&self->refs));
  if (rc == 0u) delete self;
  return rc;
}
HRESULT STDMETHODCALLTYPE exec_invoke(ExecScriptHandler* self, HRESULT hr, LPCWSTR json_res) {
  if (auto reg = self->registry.lock()) {
    const int32_t st = SUCCEEDED(hr) ? NV_MOD_OK : NV_MOD_INTERNAL_ERROR;
    std::string val =
        (SUCCEEDED(hr) && json_res != nullptr) ? wide_to_utf8(json_res) : std::string();
    (void)reg->evals_.complete(self->request_id, st, std::move(val));
  }
  return S_OK;
}
constexpr ExecScriptVtbl kExecScriptVtbl = {exec_qi, exec_addref, exec_release, exec_invoke};

struct CreateCtrlHandler;
struct CreateCtrlVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(CreateCtrlHandler*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(CreateCtrlHandler*);
  ULONG(STDMETHODCALLTYPE* Release)(CreateCtrlHandler*);
  HRESULT(STDMETHODCALLTYPE* Invoke)(CreateCtrlHandler*, HRESULT, abi::ICoreWebView2Controller*);
};
struct CreateCtrlHandler {
  const CreateCtrlVtbl* lpVtbl;
  LONG refs;
  std::weak_ptr<WinWebViewSession> session;
  LoaderRef* loader;
};

HRESULT STDMETHODCALLTYPE ctrl_qi(CreateCtrlHandler* self, REFIID riid, void** ppv) {
  if (ppv == nullptr) return E_POINTER;
  if (IsEqualGUID(riid, IID_IUnknown) || IsEqualGUID(riid, abi::kIidCreateCtrlHandler)) {
    *ppv = self;
    ::InterlockedIncrement(&self->refs);
    return S_OK;
  }
  *ppv = nullptr;
  return E_NOINTERFACE;
}
ULONG STDMETHODCALLTYPE ctrl_addref(CreateCtrlHandler* self) {
  return static_cast<ULONG>(::InterlockedIncrement(&self->refs));
}
ULONG STDMETHODCALLTYPE ctrl_release(CreateCtrlHandler* self) {
  const ULONG rc = static_cast<ULONG>(::InterlockedDecrement(&self->refs));
  if (rc == 0u) {
    release_loader(self->loader);
    delete self;
  }
  return rc;
}
HRESULT STDMETHODCALLTYPE ctrl_invoke(CreateCtrlHandler* self, HRESULT hr,
                                      abi::ICoreWebView2Controller* ctrl) {
  auto s = self->session.lock();
  if (!s || s->closed.load(std::memory_order_acquire) || FAILED(hr) || ctrl == nullptr) {
    if (ctrl != nullptr) (void)ctrl->lpVtbl->Close(ctrl);
    return S_OK;
  }
  ctrl->lpVtbl->AddRef(ctrl);
  s->controller = ctrl;
  RECT bounds{0, 0, s->width, s->height};
  (void)ctrl->lpVtbl->put_Bounds(ctrl, bounds);
  (void)ctrl->lpVtbl->put_IsVisible(ctrl, s->visible ? TRUE : FALSE);

  abi::ICoreWebView2* wv2 = nullptr;
  if (SUCCEEDED(ctrl->lpVtbl->get_CoreWebView2(ctrl, &wv2)) && wv2 != nullptr) {
    s->webview = wv2;
    abi::ICoreWebView2Settings* settings = nullptr;
    if (SUCCEEDED(wv2->lpVtbl->get_Settings(wv2, &settings)) && settings != nullptr) {
      (void)settings->lpVtbl->put_IsScriptEnabled(settings, s->javascript_enabled ? TRUE : FALSE);
      (void)settings->lpVtbl->put_IsWebMessageEnabled(settings, TRUE);
      if (s->user_agent.has_value() && !s->user_agent->empty()) {
        abi::ICoreWebView2Settings2* s2 = nullptr;
        if (SUCCEEDED(settings->lpVtbl->QueryInterface(settings, abi::kIidSettings2,
                                                       reinterpret_cast<void**>(&s2))) &&
            s2 != nullptr) {
          const std::wstring wua = utf8_to_wide(*s->user_agent);
          (void)s2->lpVtbl->put_UserAgent(s2, wua.c_str());
          s2->lpVtbl->base.Release(reinterpret_cast<abi::ICoreWebView2Settings*>(s2));
        }
      }
      settings->lpVtbl->Release(settings);
    }

    auto* nav_start = new NavStartingHandler{&kNavStartingVtbl, 1, s};
    if (SUCCEEDED(wv2->lpVtbl->add_NavigationStarting(wv2, nav_start, &s->tok_nav_start))) {
      s->has_tok_nav_start = true;
    }
    nav_start_release(nav_start);

    auto* nav_done = new NavCompletedHandler{&kNavCompletedVtbl, 1, s};
    if (SUCCEEDED(wv2->lpVtbl->add_NavigationCompleted(wv2, nav_done, &s->tok_nav_done))) {
      s->has_tok_nav_done = true;
    }
    nav_done_release(nav_done);

    auto* web_msg = new WebMessageHandler{&kWebMessageVtbl, 1, s};
    if (SUCCEEDED(wv2->lpVtbl->add_WebMessageReceived(wv2, web_msg, &s->tok_web_msg))) {
      s->has_tok_web_msg = true;
    }
    web_msg_release(web_msg);

    if (s->has_pending_html) {
      const std::wstring whtml = utf8_to_wide(s->pending_html);
      (void)wv2->lpVtbl->NavigateToString(wv2, whtml.c_str());
      s->has_pending_html = false;
      s->pending_html.clear();
    } else if (!s->last_url.empty()) {
      const std::wstring wurl = utf8_to_wide(s->last_url);
      (void)wv2->lpVtbl->Navigate(wv2, wurl.c_str());
    }
  }
  return S_OK;
}
constexpr CreateCtrlVtbl kCreateCtrlVtbl = {ctrl_qi, ctrl_addref, ctrl_release, ctrl_invoke};

struct CreateEnvHandler;
struct CreateEnvVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(CreateEnvHandler*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(CreateEnvHandler*);
  ULONG(STDMETHODCALLTYPE* Release)(CreateEnvHandler*);
  HRESULT(STDMETHODCALLTYPE* Invoke)(CreateEnvHandler*, HRESULT, abi::ICoreWebView2Environment*);
};
struct CreateEnvHandler {
  const CreateEnvVtbl* lpVtbl;
  LONG refs;
  std::weak_ptr<WinWebViewSession> session;
  LoaderRef* loader;
};

HRESULT STDMETHODCALLTYPE env_qi(CreateEnvHandler* self, REFIID riid, void** ppv) {
  if (ppv == nullptr) return E_POINTER;
  if (IsEqualGUID(riid, IID_IUnknown) || IsEqualGUID(riid, abi::kIidCreateEnvHandler)) {
    *ppv = self;
    ::InterlockedIncrement(&self->refs);
    return S_OK;
  }
  *ppv = nullptr;
  return E_NOINTERFACE;
}
ULONG STDMETHODCALLTYPE env_addref(CreateEnvHandler* self) {
  return static_cast<ULONG>(::InterlockedIncrement(&self->refs));
}
ULONG STDMETHODCALLTYPE env_release(CreateEnvHandler* self) {
  const ULONG rc = static_cast<ULONG>(::InterlockedDecrement(&self->refs));
  if (rc == 0u) {
    release_loader(self->loader);
    delete self;
  }
  return rc;
}
HRESULT STDMETHODCALLTYPE env_invoke(CreateEnvHandler* self, HRESULT hr,
                                     abi::ICoreWebView2Environment* env) {
  auto s = self->session.lock();
  if (!s || s->closed.load(std::memory_order_acquire) || FAILED(hr) || env == nullptr) {
    return S_OK;
  }
  env->lpVtbl->AddRef(env);
  s->env = env;
  HWND target = static_cast<HWND>(s->host_hwnd);
  if (target != nullptr && ::IsWindow(target)) {
    addref_loader(self->loader);
    auto* ch = new CreateCtrlHandler{&kCreateCtrlVtbl, 1, s, self->loader};
    (void)env->lpVtbl->CreateCoreWebView2Controller(env, target, ch);
    ctrl_release(ch);
  }
  return S_OK;
}
constexpr CreateEnvVtbl kCreateEnvVtbl = {env_qi, env_addref, env_release, env_invoke};

}  // namespace

void ensure_webview2_init(const std::shared_ptr<WinWebViewSession>& s) noexcept {
  if (!s || s->closed.load(std::memory_order_acquire) || s->loader == nullptr) return;
  HWND hwnd = static_cast<HWND>(s->host_hwnd);
  if (hwnd == nullptr || !::IsWindow(hwnd)) return;
  if (s->controller != nullptr) {
    (void)s->controller->lpVtbl->put_ParentWindow(s->controller, hwnd);
    RECT bounds{0, 0, s->width, s->height};
    (void)s->controller->lpVtbl->put_Bounds(s->controller, bounds);
    (void)s->controller->lpVtbl->put_IsVisible(s->controller, s->visible ? TRUE : FALSE);
    return;
  }
  if (s->env != nullptr) {
    addref_loader(s->loader);
    auto* ch = new CreateCtrlHandler{&kCreateCtrlVtbl, 1, s, s->loader};
    (void)s->env->lpVtbl->CreateCoreWebView2Controller(s->env, hwnd, ch);
    ctrl_release(ch);
    return;
  }
  if (!s->init_started) {
    s->init_started = true;
    addref_loader(s->loader);
    auto* eh = new CreateEnvHandler{&kCreateEnvVtbl, 1, s, s->loader};
    const HRESULT hr = s->loader->create_env(nullptr, nullptr, nullptr, eh);
    env_release(eh);
    if (FAILED(hr)) s->init_started = false;
  }
}

HRESULT execute_webview2_script(const std::shared_ptr<WinWebViewRegistry>& registry,
                                abi::ICoreWebView2* webview, uint64_t request_id,
                                std::string_view script) {
  const std::wstring wjs = utf8_to_wide(script);
  auto* handler = new ExecScriptHandler{&kExecScriptVtbl, 1, registry, request_id};
  const HRESULT hr = webview->lpVtbl->ExecuteScript(webview, wjs.c_str(), handler);
  exec_release(handler);
  return hr;
}

}  // namespace nv::webview_windows

#endif  // defined(_WIN32)

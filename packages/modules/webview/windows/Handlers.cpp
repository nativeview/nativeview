// Win32 WebView2 COM completion & event handler implementations with strict refcounting.
#include "Internal.hpp"

#include <nv/webview/proxy_c.h>
#include <nv/webview/validation.hpp>

#if defined(_WIN32)

namespace nv::webview_windows {

namespace hy = nv::hybrid;
namespace wv = nv::webview_cxx;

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
  bool allowed_html_data = false;
  if (!wv::is_safe_url(url)) {
    BOOL user_init = TRUE;
    const HRESULT ui_hr = args->lpVtbl->get_IsUserInitiated(args, &user_init);
    if (SUCCEEDED(ui_hr) && user_init == FALSE &&
        nv::host::ascii_starts_with_ci(url, "data:text/html")) {
      std::lock_guard<std::mutex> lock(s->mu);
      if (s->expected_html_navs > 0u) {
        s->expected_html_navs = 0u;
        allowed_html_data = true;
      }
    }
    if (!allowed_html_data) {
      (void)args->lpVtbl->put_Cancel(args, TRUE);
      return S_OK;
    }
  }
  NvSurfaceToken owner{};
  uint32_t sid = 0u;
  std::string reported_url;
  std::shared_ptr<WinWebViewRegistry> reg;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    s->is_loading = true;
    s->progress_bps = 1000u;
    if (!allowed_html_data) {
      s->expected_html_navs = 0u;
      s->last_url = url;
    } else if (s->last_url.empty()) {
      s->last_url = "about:blank";
    }
    reported_url = s->last_url;
    owner = s->owner;
    sid = s->session_id;
    reg = s->registry.lock();
  }
  if (reg && owner.surface_id != 0u) {
    const NvDirectEventSink sink = reg->sink();
    if (sink.emit_fn != nullptr) {
      (void)hy::WebViewHostRegistration::pushLoadStart(sink, owner, sid, reported_url);
    }
  }
  return S_OK;
}
constexpr NavStartingVtbl kNavStartingVtbl = {
    com_qi<NavStartingHandler, &abi::kIidNavStartingHandler>,
    com_addref<NavStartingHandler>,
    com_release<NavStartingHandler>,
    nav_start_invoke,
};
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

HRESULT STDMETHODCALLTYPE nav_done_invoke(NavCompletedHandler* self, abi::ICoreWebView2* sender,
                                          abi::ICoreWebView2NavCompletedArgs* args) {
  auto s = self->session.lock();
  if (!s || s->closed.load(std::memory_order_acquire) || args == nullptr) return S_OK;
  BOOL ok = FALSE;
  int err_status = 0;
  (void)args->lpVtbl->get_IsSuccess(args, &ok);
  (void)args->lpVtbl->get_WebErrorStatus(args, &err_status);
  std::string live_url;
  BOOL back = FALSE;
  BOOL fwd = FALSE;
  if (sender != nullptr) {
    LPWSTR src = nullptr;
    if (SUCCEEDED(sender->lpVtbl->get_Source(sender, &src)) && src != nullptr) {
      live_url = wide_to_utf8(src);
      ::CoTaskMemFree(src);
    }
    if (ok) {
      (void)sender->lpVtbl->get_CanGoBack(sender, &back);
      (void)sender->lpVtbl->get_CanGoForward(sender, &fwd);
    }
  }
  NvSurfaceToken owner{};
  uint32_t sid = 0u;
  bool allows_bf = false;
  std::string final_url;
  std::shared_ptr<WinWebViewRegistry> reg;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    s->is_loading = false;
    s->expected_html_navs = 0u;
    s->progress_bps = ok ? 10000u : 0u;
    if (!live_url.empty()) s->last_url = std::move(live_url);
    final_url = s->last_url;
    allows_bf = s->allows_back_forward;
    owner = s->owner;
    sid = s->session_id;
    reg = s->registry.lock();
  }
  if (reg && owner.surface_id != 0u) {
    const NvDirectEventSink sink = reg->sink();
    if (sink.emit_fn != nullptr) {
      if (ok) {
        (void)hy::WebViewHostRegistration::pushLoadEnd(sink, owner, sid, final_url,
                                                       allows_bf && (back != FALSE),
                                                       allows_bf && (fwd != FALSE));
      } else {
        (void)hy::WebViewHostRegistration::pushError(sink, owner, sid, err_status,
                                                     "WebView2 navigation failed");
      }
    }
  }
  return S_OK;
}
constexpr NavCompletedVtbl kNavCompletedVtbl = {
    com_qi<NavCompletedHandler, &abi::kIidNavCompletedHandler>,
    com_addref<NavCompletedHandler>,
    com_release<NavCompletedHandler>,
    nav_done_invoke,
};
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
  NvSurfaceToken owner{};
  uint32_t sid = 0u;
  std::shared_ptr<WinWebViewRegistry> reg;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    owner = s->owner;
    sid = s->session_id;
    reg = s->registry.lock();
  }
  if (reg && owner.surface_id != 0u) {
    const NvDirectEventSink sink = reg->sink();
    if (sink.emit_fn != nullptr) {
      const std::string_view bounded = wv::clamp_message_body(utf8);
      (void)hy::WebViewHostRegistration::pushMessage(sink, owner, sid, bounded);
    }
  }
  return S_OK;
}
constexpr WebMessageVtbl kWebMessageVtbl = {
    com_qi<WebMessageHandler, &abi::kIidWebMessageHandler>,
    com_addref<WebMessageHandler>,
    com_release<WebMessageHandler>,
    web_msg_invoke,
};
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

HRESULT STDMETHODCALLTYPE exec_invoke(ExecScriptHandler* self, HRESULT hr, LPCWSTR json_res) {
  if (auto reg = self->registry.lock()) {
    const int32_t st = SUCCEEDED(hr) ? NV_MOD_OK : NV_MOD_INTERNAL_ERROR;
    std::string val =
        (SUCCEEDED(hr) && json_res != nullptr) ? wide_to_utf8(json_res) : std::string();
    (void)reg->evals_.complete(self->request_id, st, std::move(val));
  }
  return S_OK;
}
constexpr ExecScriptVtbl kExecScriptVtbl = {
    com_qi<ExecScriptHandler, &abi::kIidExecuteScriptHandler>,
    com_addref<ExecScriptHandler>,
    com_release<ExecScriptHandler>,
    exec_invoke,
};

struct FrameNavHandler;
struct FrameNavVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(FrameNavHandler*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(FrameNavHandler*);
  ULONG(STDMETHODCALLTYPE* Release)(FrameNavHandler*);
  HRESULT(STDMETHODCALLTYPE* Invoke)(FrameNavHandler*, abi::ICoreWebView2*,
                                     abi::ICoreWebView2NavStartingArgs*);
};
struct FrameNavHandler {
  const FrameNavVtbl* lpVtbl;
  LONG refs;
  std::weak_ptr<WinWebViewSession> session;
};

HRESULT STDMETHODCALLTYPE frame_nav_invoke(FrameNavHandler* self, abi::ICoreWebView2*,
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
  }
  return S_OK;
}
constexpr FrameNavVtbl kFrameNavVtbl = {
    com_qi<FrameNavHandler, &abi::kIidNavStartingHandler>,
    com_addref<FrameNavHandler>,
    com_release<FrameNavHandler>,
    frame_nav_invoke,
};

struct PermReqHandler;
struct PermReqVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(PermReqHandler*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(PermReqHandler*);
  ULONG(STDMETHODCALLTYPE* Release)(PermReqHandler*);
  HRESULT(STDMETHODCALLTYPE* Invoke)(PermReqHandler*, abi::ICoreWebView2*,
                                     abi::ICoreWebView2PermissionRequestedArgs*);
};
struct PermReqHandler {
  const PermReqVtbl* lpVtbl;
  LONG refs;
};

HRESULT STDMETHODCALLTYPE perm_req_invoke(PermReqHandler*, abi::ICoreWebView2*,
                                          abi::ICoreWebView2PermissionRequestedArgs* args) {
  if (args != nullptr) (void)args->lpVtbl->put_State(args, abi::kPermissionStateDeny);
  return S_OK;
}
constexpr PermReqVtbl kPermReqVtbl = {
    com_qi<PermReqHandler, &abi::kIidPermissionRequestedHandler>,
    com_addref<PermReqHandler>,
    com_release<PermReqHandler>,
    perm_req_invoke,
};

struct NewWindowHandler;
struct NewWindowVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NewWindowHandler*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NewWindowHandler*);
  ULONG(STDMETHODCALLTYPE* Release)(NewWindowHandler*);
  HRESULT(STDMETHODCALLTYPE* Invoke)(NewWindowHandler*, abi::ICoreWebView2*,
                                     abi::ICoreWebView2NewWindowRequestedArgs*);
};
struct NewWindowHandler {
  const NewWindowVtbl* lpVtbl;
  LONG refs;
};

HRESULT STDMETHODCALLTYPE new_win_invoke(NewWindowHandler*, abi::ICoreWebView2*,
                                         abi::ICoreWebView2NewWindowRequestedArgs* args) {
  if (args != nullptr) (void)args->lpVtbl->put_Handled(args, TRUE);
  return S_OK;
}
constexpr NewWindowVtbl kNewWindowVtbl = {
    com_qi<NewWindowHandler, &abi::kIidNewWindowRequestedHandler>,
    com_addref<NewWindowHandler>,
    com_release<NewWindowHandler>,
    new_win_invoke,
};

struct WebResHandler;
struct WebResVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(WebResHandler*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(WebResHandler*);
  ULONG(STDMETHODCALLTYPE* Release)(WebResHandler*);
  HRESULT(STDMETHODCALLTYPE* Invoke)(WebResHandler*, abi::ICoreWebView2*,
                                     abi::ICoreWebView2WebResourceRequestedArgs*);
};
struct WebResHandler {
  const WebResVtbl* lpVtbl;
  LONG refs;
  std::weak_ptr<WinWebViewSession> session;
  abi::ICoreWebView2Environment* env;
  ~WebResHandler() {
    if (env != nullptr) env->lpVtbl->Release(env);
  }
};

HRESULT STDMETHODCALLTYPE web_res_invoke(WebResHandler* self, abi::ICoreWebView2*,
                                         abi::ICoreWebView2WebResourceRequestedArgs* args) {
  auto s = self->session.lock();
  if (!s) return S_OK;
  if (args == nullptr) return E_FAIL;
  abi::ICoreWebView2WebResourceRequest* req = nullptr;
  bool allowed = false;
  if (SUCCEEDED(args->lpVtbl->get_Request(args, &req)) && req != nullptr) {
    LPWSTR raw_uri = nullptr;
    std::string url;
    if (SUCCEEDED(req->lpVtbl->get_Uri(req, &raw_uri)) && raw_uri != nullptr) {
      url = wide_to_utf8(raw_uri);
      ::CoTaskMemFree(raw_uri);
      allowed = nv_webview_is_allowed_guest_resource_url(url.data(), url.size());
    }
    req->lpVtbl->Release(req);
  }
  if (allowed) return S_OK;

  bool blocked = false;
  if (self->env != nullptr) {
    void* resp = nullptr;
    if (SUCCEEDED(self->env->lpVtbl->CreateWebResourceResponse(
            self->env, nullptr, 403, L"Forbidden", L"Connection: close", &resp)) &&
        resp != nullptr) {
      blocked = SUCCEEDED(args->lpVtbl->put_Response(args, resp));
      static_cast<IUnknown*>(resp)->Release();
    }
  }
  if (!blocked) {
    abi::ICoreWebView2Controller* ctrl = nullptr;
    {
      std::lock_guard<std::mutex> lock(s->mu);
      ctrl = addref_controller_locked(*s);
    }
    if (ctrl != nullptr) {
      (void)ctrl->lpVtbl->Close(ctrl);
      ctrl->lpVtbl->Release(ctrl);
    }
    latch_init_failure(s, NV_MOD_INTERNAL_ERROR, "WebView2 guest resource filter failed");
    return E_FAIL;
  }
  return S_OK;
}
constexpr WebResVtbl kWebResVtbl = {
    com_qi<WebResHandler, &abi::kIidWebResourceRequestedHandler>,
    com_addref<WebResHandler>,
    com_release<WebResHandler>,
    web_res_invoke,
};

}  // namespace

HandlerTokens attach_session_handlers(const std::shared_ptr<WinWebViewSession>& s,
                                      abi::ICoreWebView2* wv2) noexcept {
  HandlerTokens t{};
  auto* nav_start = new NavStartingHandler{&kNavStartingVtbl, 1, s};
  t.has_nav_start = SUCCEEDED(wv2->lpVtbl->add_NavigationStarting(wv2, nav_start, &t.nav_start));
  com_release(nav_start);

  auto* nav_done = new NavCompletedHandler{&kNavCompletedVtbl, 1, s};
  t.has_nav_done = SUCCEEDED(wv2->lpVtbl->add_NavigationCompleted(wv2, nav_done, &t.nav_done));
  com_release(nav_done);

  auto* web_msg = new WebMessageHandler{&kWebMessageVtbl, 1, s};
  t.has_web_msg = SUCCEEDED(wv2->lpVtbl->add_WebMessageReceived(wv2, web_msg, &t.web_msg));
  com_release(web_msg);

  auto* frame_nav = new FrameNavHandler{&kFrameNavVtbl, 1, s};
  t.has_frame_nav =
      SUCCEEDED(wv2->lpVtbl->add_FrameNavigationStarting(wv2, frame_nav, &t.frame_nav));
  com_release(frame_nav);

  auto* new_win = new NewWindowHandler{&kNewWindowVtbl, 1};
  t.has_new_win = SUCCEEDED(wv2->lpVtbl->add_NewWindowRequested(wv2, new_win, &t.new_win));
  com_release(new_win);

  if (s->route) {
    auto* perm = new PermReqHandler{&kPermReqVtbl, 1};
    t.has_perm_req = SUCCEEDED(wv2->lpVtbl->add_PermissionRequested(wv2, perm, &t.perm_req));
    com_release(perm);

    abi::ICoreWebView2Environment* env = nullptr;
    {
      std::lock_guard<std::mutex> lock(s->mu);
      if (s->env != nullptr) {
        s->env->lpVtbl->AddRef(s->env);
        env = s->env;
      }
    }
    t.has_res_filter =
        env != nullptr &&
        SUCCEEDED(wv2->lpVtbl->AddWebResourceRequestedFilter(wv2, L"*", abi::kWebResourceContextAll));
    if (t.has_res_filter) {
      auto* res = new WebResHandler{&kWebResVtbl, 1, s, env};
      t.has_web_res = SUCCEEDED(wv2->lpVtbl->add_WebResourceRequested(wv2, res, &t.web_res));
      com_release(res);
    } else if (env != nullptr) {
      env->lpVtbl->Release(env);
    }
  }
  return t;
}

void detach_session_handlers(abi::ICoreWebView2* wv2, const HandlerTokens& t) noexcept {
  if (wv2 == nullptr) return;
  if (t.has_nav_start) (void)wv2->lpVtbl->remove_NavigationStarting(wv2, t.nav_start);
  if (t.has_nav_done) (void)wv2->lpVtbl->remove_NavigationCompleted(wv2, t.nav_done);
  if (t.has_web_msg) (void)wv2->lpVtbl->remove_WebMessageReceived(wv2, t.web_msg);
  if (t.has_frame_nav) (void)wv2->lpVtbl->remove_FrameNavigationStarting(wv2, t.frame_nav);
  if (t.has_new_win) (void)wv2->lpVtbl->remove_NewWindowRequested(wv2, t.new_win);
  if (t.has_perm_req) (void)wv2->lpVtbl->remove_PermissionRequested(wv2, t.perm_req);
  if (t.has_web_res) (void)wv2->lpVtbl->remove_WebResourceRequested(wv2, t.web_res);
  if (t.has_res_filter) {
    (void)wv2->lpVtbl->RemoveWebResourceRequestedFilter(wv2, L"*", abi::kWebResourceContextAll);
  }
}

HRESULT execute_webview2_script(const std::shared_ptr<WinWebViewRegistry>& registry,
                                abi::ICoreWebView2* webview, uint64_t request_id,
                                std::string_view script) {
  const std::wstring wjs = nv::host::utf8_to_wstring_lossy(script);
  auto* handler = new ExecScriptHandler{&kExecScriptVtbl, 1, registry, request_id};
  const HRESULT hr = webview->lpVtbl->ExecuteScript(webview, wjs.c_str(), handler);
  com_release(handler);
  return hr;
}

}  // namespace nv::webview_windows

#endif  // defined(_WIN32)

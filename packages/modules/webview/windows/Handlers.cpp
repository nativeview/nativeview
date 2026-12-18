// Win32 WebView2 COM completion & event handler implementations with strict refcounting.
#include "Internal.hpp"

#include <nv/webview/validation.hpp>

#if defined(_WIN32)

#include "Isolation.hpp"

namespace nv::webview_windows {

namespace hy = nv::hybrid;
namespace wv = nv::webview_cxx;

namespace {

void latch_init_failure(const std::shared_ptr<WinWebViewSession>& s, int32_t code,
                        std::string_view message) noexcept {
  NvSurfaceToken owner{};
  uint32_t sid = 0u;
  std::shared_ptr<WinWebViewRegistry> reg;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    if (s->init_failed) return;
    s->init_failed = true;
    s->init_started = false;
    s->ctrl_init_started = false;
    owner = s->owner;
    sid = s->session_id;
    reg = s->registry.lock();
  }
  if (reg && owner.surface_id != 0u) {
    const NvDirectEventSink sink = reg->sink();
    if (sink.emit_fn != nullptr) {
      (void)hy::WebViewHostRegistration::pushError(sink, owner, sid, code, message);
    }
  }
}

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
};

HRESULT STDMETHODCALLTYPE ctrl_invoke(CreateCtrlHandler* self, HRESULT hr,
                                      abi::ICoreWebView2Controller* ctrl) {
  auto s = self->session.lock();
  if (!s) {
    if (ctrl != nullptr) (void)ctrl->lpVtbl->Close(ctrl);
    return S_OK;
  }
  if (FAILED(hr) || ctrl == nullptr) {
    if (ctrl != nullptr) (void)ctrl->lpVtbl->Close(ctrl);
    latch_init_failure(s, FAILED(hr) ? static_cast<int32_t>(hr) : NV_MOD_INTERNAL_ERROR,
                       "WebView2 controller creation failed");
    return S_OK;
  }

  bool reject_ctrl = false;
  int width = 0;
  int height = 0;
  bool visible = false;
  bool js_enabled = true;
  std::optional<std::string> user_agent;
  bool has_html = false;
  std::string pending_html;
  std::string initial_url;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    s->ctrl_init_started = false;
    if (s->closed.load(std::memory_order_acquire) || s->controller != nullptr) {
      reject_ctrl = true;
    } else {
      ctrl->lpVtbl->AddRef(ctrl);
      s->controller = ctrl;
      width = s->width;
      height = s->height;
      visible = s->visible;
      js_enabled = s->javascript_enabled;
      user_agent = s->user_agent;
      has_html = s->has_pending_html;
      if (has_html) {
        pending_html = std::move(s->pending_html);
        s->has_pending_html = false;
      } else {
        initial_url = s->last_url;
      }
    }
  }
  if (reject_ctrl) {
    (void)ctrl->lpVtbl->Close(ctrl);
    return S_OK;
  }

  RECT bounds{0, 0, width, height};
  (void)ctrl->lpVtbl->put_Bounds(ctrl, bounds);
  (void)ctrl->lpVtbl->NotifyParentWindowPositionChanged(ctrl);
  (void)ctrl->lpVtbl->put_IsVisible(ctrl, visible ? TRUE : FALSE);

  abi::ICoreWebView2* wv2 = nullptr;
  if (SUCCEEDED(ctrl->lpVtbl->get_CoreWebView2(ctrl, &wv2)) && wv2 != nullptr) {
    abi::ICoreWebView2Settings* settings = nullptr;
    if (SUCCEEDED(wv2->lpVtbl->get_Settings(wv2, &settings)) && settings != nullptr) {
      (void)settings->lpVtbl->put_IsScriptEnabled(settings, js_enabled ? TRUE : FALSE);
      (void)settings->lpVtbl->put_IsWebMessageEnabled(settings, TRUE);
      if (user_agent.has_value() && !user_agent->empty()) {
        abi::ICoreWebView2Settings2* s2 = nullptr;
        if (SUCCEEDED(settings->lpVtbl->QueryInterface(settings, abi::kIidSettings2,
                                                       reinterpret_cast<void**>(&s2))) &&
            s2 != nullptr) {
          const std::wstring wua = nv::host::utf8_to_wstring_lossy(*user_agent);
          (void)s2->lpVtbl->put_UserAgent(s2, wua.c_str());
          s2->lpVtbl->base.Release(reinterpret_cast<abi::ICoreWebView2Settings*>(s2));
        }
      }
      settings->lpVtbl->Release(settings);
    }

    abi::EventRegistrationToken tok_start{};
    abi::EventRegistrationToken tok_done{};
    abi::EventRegistrationToken tok_msg{};
    bool has_start = false;
    bool has_done = false;
    bool has_msg = false;

    auto* nav_start = new NavStartingHandler{&kNavStartingVtbl, 1, s};
    has_start = SUCCEEDED(wv2->lpVtbl->add_NavigationStarting(wv2, nav_start, &tok_start));
    com_release(nav_start);

    auto* nav_done = new NavCompletedHandler{&kNavCompletedVtbl, 1, s};
    has_done = SUCCEEDED(wv2->lpVtbl->add_NavigationCompleted(wv2, nav_done, &tok_done));
    com_release(nav_done);

    auto* web_msg = new WebMessageHandler{&kWebMessageVtbl, 1, s};
    has_msg = SUCCEEDED(wv2->lpVtbl->add_WebMessageReceived(wv2, web_msg, &tok_msg));
    com_release(web_msg);

    bool closed_race = false;
    {
      std::lock_guard<std::mutex> lock(s->mu);
      if (s->closed.load(std::memory_order_acquire)) {
        closed_race = true;
      } else {
        wv2->lpVtbl->AddRef(wv2);
        s->webview = wv2;
        s->tok_nav_start = tok_start;
        s->tok_nav_done = tok_done;
        s->tok_web_msg = tok_msg;
        s->has_tok_nav_start = has_start;
        s->has_tok_nav_done = has_done;
        s->has_tok_web_msg = has_msg;
      }
    }
    if (closed_race) {
      if (has_start) (void)wv2->lpVtbl->remove_NavigationStarting(wv2, tok_start);
      if (has_done) (void)wv2->lpVtbl->remove_NavigationCompleted(wv2, tok_done);
      if (has_msg) (void)wv2->lpVtbl->remove_WebMessageReceived(wv2, tok_msg);
    } else if (has_html) {
      const std::wstring whtml = nv::host::utf8_to_wstring_lossy(pending_html);
      {
        std::lock_guard<std::mutex> lock(s->mu);
        s->expected_html_navs = 1u;
      }
      const HRESULT nhr = wv2->lpVtbl->NavigateToString(wv2, whtml.c_str());
      if (FAILED(nhr)) {
        std::lock_guard<std::mutex> lock(s->mu);
        s->expected_html_navs = 0u;
      }
    } else if (!initial_url.empty()) {
      const std::wstring wurl = nv::host::utf8_to_wstring_lossy(initial_url);
      (void)wv2->lpVtbl->Navigate(wv2, wurl.c_str());
    }
    wv2->lpVtbl->Release(wv2);
  }
  return S_OK;
}
constexpr CreateCtrlVtbl kCreateCtrlVtbl = {
    com_qi<CreateCtrlHandler, &abi::kIidCreateCtrlHandler>,
    com_addref<CreateCtrlHandler>,
    com_release<CreateCtrlHandler>,
    ctrl_invoke,
};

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
};

void start_env_for_session(const std::shared_ptr<WinWebViewSession>& s,
                           abi::CreateEnvWithOptionsFn create_env, bool ephemeral,
                           const std::optional<std::string>& data_partition,
                           bool use_partition_udf) noexcept;

void start_controller_for_session(const std::shared_ptr<WinWebViewSession>& s,
                                  abi::ICoreWebView2Environment* env, HWND target, bool ephemeral,
                                  const std::optional<std::string>& data_partition,
                                  bool using_part_udf, uint32_t session_id) noexcept {
  auto* ch = new CreateCtrlHandler{&kCreateCtrlVtbl, 1, s};
  const auto res = isolation::create_controller_with_isolation(
      env, target, ephemeral, data_partition, using_part_udf, session_id, ch);
  com_release(ch);
  env->lpVtbl->Release(env);
  if (res.status == isolation::ControllerCreateStatus::kNeedPartitionUserDataFallback) {
    // Single-shot fallback for older WebView2 runtimes lacking Environment10.
    abi::ICoreWebView2Environment* old_env = nullptr;
    bool can_fallback = false;
    {
      std::lock_guard<std::mutex> lock(s->mu);
      if (!s->using_partition_user_data && !s->closed.load(std::memory_order_acquire)) {
        s->using_partition_user_data = true;
        s->ctrl_init_started = false;
        s->init_started = true;
        old_env = std::exchange(s->env, nullptr);
        can_fallback = true;
      }
    }
    if (old_env != nullptr) old_env->lpVtbl->Release(old_env);
    if (can_fallback) {
      start_env_for_session(s, get_webview2_create_env(), ephemeral, data_partition, true);
    } else {
      latch_init_failure(s, static_cast<int32_t>(res.hr),
                         "WebView2 isolated controller creation failed");
    }
  } else if (res.status == isolation::ControllerCreateStatus::kFailed) {
    latch_init_failure(s, static_cast<int32_t>(res.hr),
                       "WebView2 isolated controller creation failed");
  }
}

HRESULT STDMETHODCALLTYPE env_invoke(CreateEnvHandler* self, HRESULT hr,
                                     abi::ICoreWebView2Environment* env) {
  auto s = self->session.lock();
  if (!s) return S_OK;
  if (FAILED(hr) || env == nullptr) {
    latch_init_failure(s, FAILED(hr) ? static_cast<int32_t>(hr) : NV_MOD_INTERNAL_ERROR,
                       "WebView2 environment initialization failed");
    return S_OK;
  }
  HWND target = nullptr;
  abi::ICoreWebView2Environment* start_env = nullptr;
  bool ephemeral = false;
  std::optional<std::string> data_partition;
  bool using_part_udf = false;
  uint32_t session_id = 0u;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    if (s->closed.load(std::memory_order_acquire) || s->init_failed) return S_OK;
    if (s->env == nullptr) {
      env->lpVtbl->AddRef(env);
      s->env = env;
    }
    target = static_cast<HWND>(s->host_hwnd);
    if (target != nullptr && ::IsWindow(target) && s->controller == nullptr &&
        !s->ctrl_init_started) {
      s->ctrl_init_started = true;
      s->env->lpVtbl->AddRef(s->env);
      start_env = s->env;
      ephemeral = s->ephemeral;
      data_partition = s->data_partition;
      using_part_udf = s->using_partition_user_data;
      session_id = s->session_id;
    }
  }
  if (start_env != nullptr) {
    start_controller_for_session(s, start_env, target, ephemeral, data_partition, using_part_udf,
                                 session_id);
  }
  return S_OK;
}
constexpr CreateEnvVtbl kCreateEnvVtbl = {
    com_qi<CreateEnvHandler, &abi::kIidCreateEnvHandler>,
    com_addref<CreateEnvHandler>,
    com_release<CreateEnvHandler>,
    env_invoke,
};

void start_env_for_session(const std::shared_ptr<WinWebViewSession>& s,
                           abi::CreateEnvWithOptionsFn create_env, bool ephemeral,
                           const std::optional<std::string>& data_partition,
                           bool use_partition_udf) noexcept {
  if (create_env == nullptr) {
    latch_init_failure(s, NV_MOD_UNSUPPORTED, "WebView2Loader.dll is unavailable");
    return;
  }
  std::optional<std::string> part_folder;
  if (use_partition_udf && !ephemeral && data_partition.has_value()) {
    part_folder = isolation::format_partition_profile_name(*data_partition);
  }
  const std::wstring user_data = isolation::user_data_folder(part_folder);
  if ((ephemeral || data_partition.has_value()) && user_data.empty()) {
    // Fail closed: never create an isolated session with a null/default userDataFolder.
    latch_init_failure(s, NV_MOD_INTERNAL_ERROR,
                       "WebView2 isolated user data folder is unavailable");
    return;
  }
  auto* eh = new CreateEnvHandler{&kCreateEnvVtbl, 1, s};
  const HRESULT hr =
      create_env(nullptr, user_data.empty() ? nullptr : user_data.c_str(), nullptr, eh);
  com_release(eh);
  if (FAILED(hr)) {
    latch_init_failure(s, static_cast<int32_t>(hr), "WebView2 environment creation failed");
  }
}

}  // namespace

void ensure_webview2_init(const std::shared_ptr<WinWebViewSession>& s) noexcept {
  const abi::CreateEnvWithOptionsFn create_env = get_webview2_create_env();
  if (!s || create_env == nullptr) return;

  HWND hwnd = nullptr;
  int width = 0;
  int height = 0;
  bool visible = false;
  abi::ICoreWebView2Controller* ctrl = nullptr;
  abi::ICoreWebView2Environment* env = nullptr;
  bool start_env_create = false;
  bool ephemeral = false;
  std::optional<std::string> data_partition;
  bool using_part_udf = false;
  uint32_t session_id = 0u;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    if (s->closed.load(std::memory_order_acquire) || s->init_failed) return;
    hwnd = static_cast<HWND>(s->host_hwnd);
    if (hwnd == nullptr || !::IsWindow(hwnd)) return;
    width = s->width;
    height = s->height;
    visible = s->visible;
    ephemeral = s->ephemeral;
    data_partition = s->data_partition;
    using_part_udf = s->using_partition_user_data;
    session_id = s->session_id;
    if (s->controller != nullptr) {
      ctrl = addref_controller_locked(*s);
    } else if (s->env != nullptr) {
      if (!s->ctrl_init_started) {
        s->ctrl_init_started = true;
        s->env->lpVtbl->AddRef(s->env);
        env = s->env;
      }
    } else if (!s->init_started) {
      s->init_started = true;
      start_env_create = true;
    }
  }

  if (ctrl != nullptr) {
    (void)ctrl->lpVtbl->put_ParentWindow(ctrl, hwnd);
    RECT bounds{0, 0, width, height};
    (void)ctrl->lpVtbl->put_Bounds(ctrl, bounds);
    (void)ctrl->lpVtbl->NotifyParentWindowPositionChanged(ctrl);
    (void)ctrl->lpVtbl->put_IsVisible(ctrl, visible ? TRUE : FALSE);
    ctrl->lpVtbl->Release(ctrl);
    return;
  }
  if (env != nullptr) {
    start_controller_for_session(s, env, hwnd, ephemeral, data_partition, using_part_udf,
                                 session_id);
    return;
  }
  if (start_env_create) {
    start_env_for_session(s, create_env, ephemeral, data_partition, using_part_udf);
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

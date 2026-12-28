// Win32 WebView2 environment & controller lifecycle initialization (split from `Handlers.cpp`).
#include "Internal.hpp"

#if defined(_WIN32)

#include "Isolation.hpp"
#include "Proxy.hpp"

namespace nv::webview_windows {

namespace hy = nv::hybrid;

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

namespace {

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
    int64_t registration = 0;
    if (s->route && FAILED(proxy::authenticate(wv2, *s->route, registration))) {
      {
        std::lock_guard<std::mutex> lock(s->mu);
        if (s->controller == ctrl) {
          s->controller = nullptr;
          ctrl->lpVtbl->Release(ctrl);
        }
      }
      wv2->lpVtbl->Release(wv2);
      (void)ctrl->lpVtbl->Close(ctrl);
      latch_init_failure(s, NV_MOD_UNSUPPORTED, "WebView2 proxy authentication unavailable");
      return S_OK;
    }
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

    const HandlerTokens tokens = attach_session_handlers(s, wv2);
    if (s->route &&
        !(tokens.has_nav_start && tokens.has_frame_nav && tokens.has_new_win &&
          tokens.has_perm_req && tokens.has_res_filter && tokens.has_web_res)) {
      {
        std::lock_guard<std::mutex> lock(s->mu);
        if (s->controller == ctrl) {
          s->controller = nullptr;
          ctrl->lpVtbl->Release(ctrl);
        }
      }
      detach_session_handlers(wv2, tokens);
      proxy::detach(wv2, registration);
      wv2->lpVtbl->Release(wv2);
      (void)ctrl->lpVtbl->Close(ctrl);
      latch_init_failure(s, NV_MOD_UNSUPPORTED, "WebView2 guest security handlers unavailable");
      return S_OK;
    }
    bool closed_race = false;
    {
      std::lock_guard<std::mutex> lock(s->mu);
      if (s->closed.load(std::memory_order_acquire)) {
        closed_race = true;
      } else {
        wv2->lpVtbl->AddRef(wv2);
        s->webview = wv2;
        s->proxy_registration = registration;
        s->tokens = tokens;
      }
    }
    if (closed_race) {
      if (s->route) proxy::detach(wv2, registration);
      detach_session_handlers(wv2, tokens);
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
  std::wstring guest_folder;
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
  if (!self->guest_folder.empty()) {
    if (SUCCEEDED(hr) && env) proxy::watch(env, self->guest_folder);
    else proxy::discard(self->guest_folder);
  }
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
  if (s->route) {
    // WebView2 shares browser processes by data folder, including their proxy flags.
    part_folder = isolation::format_ephemeral_profile_name(s->session_id);
  } else if (use_partition_udf && !ephemeral && data_partition.has_value()) {
    part_folder = isolation::format_partition_profile_name(*data_partition);
  }
  const std::wstring user_data = isolation::user_data_folder(part_folder);
  if ((ephemeral || data_partition.has_value()) && user_data.empty()) {
    latch_init_failure(s, NV_MOD_INTERNAL_ERROR,
                       "WebView2 isolated user data folder is unavailable");
    return;
  }
  if (s->route && !proxy::mark(user_data)) {
    latch_init_failure(s, NV_MOD_INTERNAL_ERROR, "Guest profile setup failed");
    return;
  }
  auto* eh = new CreateEnvHandler{&kCreateEnvVtbl, 1, s, s->route ? user_data : L""};
  const HRESULT hr = s->route
      ? proxy::start(create_env, user_data.c_str(), eh, *s->route)
      : create_env(nullptr, user_data.empty() ? nullptr : user_data.c_str(), nullptr, eh);
  com_release(eh);
  if (FAILED(hr)) {
    if (s->route) proxy::discard(user_data);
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

}  // namespace nv::webview_windows

#endif  // defined(_WIN32)

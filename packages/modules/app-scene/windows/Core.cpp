#include <nv/app_scene/windows/host.hpp>
#include <nv/host/service_registry.hpp>

#include <nv/app_scene/windows/shell_core.h>

#include <algorithm>
#include <exception>
#include <vector>

namespace nv::app_scene {

namespace {

struct InvokeThunkCtx {
  std::function<void()> fn;
  std::exception_ptr err;
};

void invoke_thunk(void* raw) noexcept {
  auto* ctx = static_cast<InvokeThunkCtx*>(raw);
  if (ctx == nullptr || !ctx->fn) return;
  try {
    ctx->fn();
  } catch (...) {
    ctx->err = std::current_exception();
  }
}

}  // namespace

WinAppSceneHost::WinAppSceneHost(NvDirectEventSink event_sink)
    : AppSceneHostBase(event_sink), core_(nv_as_win_core_create()) {}

WinAppSceneHost::~WinAppSceneHost() {
  shutdown();
  set_headless_wake_callback({});
  if (core_ != nullptr) {
    nv_as_win_core_destroy(core_);
    core_ = nullptr;
  }
}

void WinAppSceneHost::set_owner_hwnd(void* hwnd) noexcept {
  nv_as_win_set_owner_hwnd(core_, hwnd);
}

void* WinAppSceneHost::owner_hwnd() const noexcept {
  return nv_as_win_owner_hwnd(core_);
}

void* WinAppSceneHost::residency_hwnd() const noexcept {
  return nv_as_win_residency_hwnd(core_);
}

void WinAppSceneHost::wake_thunk(void* ctx) noexcept {
  auto* self = static_cast<WinAppSceneHost*>(ctx);
  if (self == nullptr) return;
  std::function<void()> cb;
  {
    std::lock_guard<std::mutex> lock(self->wake_mu_);
    cb = self->wake_cb_;
  }
  if (cb) {
    try {
      cb();
    } catch (...) {
    }
  }
}

void WinAppSceneHost::set_headless_wake_callback(std::function<void()> cb) {
  {
    std::lock_guard<std::mutex> lock(wake_mu_);
    wake_cb_ = std::move(cb);
  }
  if (core_ != nullptr) {
    const bool has_cb = [this]() {
      std::lock_guard<std::mutex> lock(wake_mu_);
      return static_cast<bool>(wake_cb_);
    }();
    nv_as_win_set_wake_callback(core_, has_cb ? &wake_thunk : nullptr, has_cb ? this : nullptr);
  }
}

bool WinAppSceneHost::post_headless_wake() noexcept {
  return core_ != nullptr && nv_as_win_post_wake(core_) != 0u;
}

int32_t WinAppSceneHost::apply_flyout_style(void* hwnd, nv::hybrid::SurfaceMaterial material,
                                            bool always_on_top, bool rounded) noexcept {
  return nv_as_win_apply_flyout_style(hwnd, static_cast<uint8_t>(material),
                                       always_on_top ? 1u : 0u, rounded ? 1u : 0u);
}

int32_t WinAppSceneHost::apply_tool_window_style(void* hwnd, bool always_on_top) noexcept {
  return nv_as_win_apply_tool_window_style(hwnd, always_on_top ? 1u : 0u);
}

std::optional<std::string> WinAppSceneHost::badge_label() const {
  const size_t len = nv_as_win_badge_copy(core_, nullptr, 0u);
  if (len == 0u) return std::nullopt;
  std::string out(len, '\0');
  (void)nv_as_win_badge_copy(core_, reinterpret_cast<uint8_t*>(out.data()), out.size());
  return out;
}

nv::hybrid::AppSceneCapabilities WinAppSceneHost::capabilities(NvSurfaceToken) {
  NvAsWinCapabilities raw{};
  nv_as_win_capabilities(core_, &raw);
  return nv::hybrid::AppSceneCapabilities{
      .supportsMultiSurface = raw.supports_multi_surface != 0u,
      .supportsAccessoryMode = raw.supports_accessory_mode != 0u,
      .supportsAnchoredFlyout = raw.supports_anchored_flyout != 0u,
      .supportsStatusItemAnchor = raw.supports_status_item_anchor != 0u,
      .supportsGlobalPositioning = raw.supports_global_positioning != 0u,
      .supportsSheet = raw.supports_sheet != 0u,
      .supportsPip = raw.supports_pip != 0u,
      .supportsBackdropMaterial = raw.supports_backdrop_material != 0u,
      .supportsAppBadge = raw.supports_app_badge != 0u,
      .reserved0 = 0u,
      .reserved1 = 0u,
      .reserved2 = 0u,
  };
}

void WinAppSceneHost::apply_progress(const detail::Progress& p) noexcept {
  nv_as_win_set_progress(core_, p.visible, p.busy, p.failed, p.paused, p.percent);
}

void WinAppSceneHost::setAppBadge(NvSurfaceToken, const std::optional<std::string>& label) {
  detail::validate_badge(label);
  const int32_t rc = nv_as_win_set_app_badge(
      core_,
      label.has_value() ? reinterpret_cast<const uint8_t*>(label->data()) : nullptr,
      label.has_value() ? label->size() : 0u,
      label.has_value() ? 1u : 0u);
  if (rc != NV_AS_WIN_OK) {
    throw nv::host::DirectError(rc, "Win32 setAppBadge failed");
  }
}

std::vector<nv::hybrid::DisplayInfo> WinAppSceneHost::listDisplays(NvSurfaceToken) {
  const size_t total = nv_as_win_list_displays(core_, nullptr, 0u);
  std::vector<NvAsWinDisplayInfo> raw(total);
  if (total > 0u) {
    const size_t written = nv_as_win_list_displays(core_, raw.data(), raw.size());
    raw.resize(std::min(written, raw.size()));
  }
  std::vector<nv::hybrid::DisplayInfo> out;
  out.reserve(raw.size());
  for (const auto& d : raw) {
    out.push_back(nv::hybrid::DisplayInfo{
        .displayId = d.display_id,
        .boundsX = d.bounds_x,
        .boundsY = d.bounds_y,
        .boundsWidth = d.bounds_width,
        .boundsHeight = d.bounds_height,
        .workX = d.work_x,
        .workY = d.work_y,
        .workWidth = d.work_width,
        .workHeight = d.work_height,
        .scaleFactor = d.scale_factor,
        .isPrimary = d.is_primary != 0u,
        .reserved0 = 0u,
        .reserved1 = 0u,
        .reserved2 = 0u,
    });
  }
  return out;
}

int32_t WinAppSceneHost::apply_os_presence(nv::hybrid::AppPresence presence) noexcept {
  return nv_as_win_set_presence(core_, static_cast<uint8_t>(presence));
}

void WinAppSceneHost::dispatch_ui_sync(std::function<void()> fn) {
  if (!fn) return;
  InvokeThunkCtx ctx{std::move(fn), nullptr};
  const int32_t rc = nv_as_win_invoke_on_ui(core_, &invoke_thunk, &ctx);
  if (rc != NV_AS_WIN_OK && rc != NV_AS_WIN_CANCELLED) {
    throw nv::host::DirectError(rc, "Win32 UI dispatch failed");
  }
  if (ctx.err) std::rethrow_exception(ctx.err);
}

namespace {
struct AppSceneWinDefaultState {
  std::mutex mu;
  std::shared_ptr<nv::host::LocalEventHub> hub;
  std::shared_ptr<WinAppSceneHost> host;
};
AppSceneWinDefaultState& default_win_state() {
  static auto* s = new AppSceneWinDefaultState();
  return *s;
}
struct AppSceneWinAutoRegister {
  AppSceneWinAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::AppSceneProvider>(
        nv::hybrid::AppSceneClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::AppSceneProvider> {
          auto& st = default_win_state();
          std::lock_guard<std::mutex> lock(st.mu);
          if (!st.hub) st.hub = std::make_shared<nv::host::LocalEventHub>();
          if (!st.host) st.host = std::make_shared<WinAppSceneHost>(st.hub->direct_event_sink());
          return st.host;
        });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::AppSceneClient::kServiceId,
        []() -> std::shared_ptr<nv::host::ServiceTransport> {
          auto& st = default_win_state();
          std::lock_guard<std::mutex> lock(st.mu);
          if (!st.hub) st.hub = std::make_shared<nv::host::LocalEventHub>();
          return st.hub;
        });
  }
};
const AppSceneWinAutoRegister g_app_scene_win_autoregister{};
}  // namespace

}  // namespace nv::app_scene

extern "C" void nv_app_scene_win_autoregister_anchor() noexcept {}

// nv-windows-shell: runs an NV app (built-in counter demo, a shared `AppModule` cdylib, or a
// paired `nv dev` server) in native Win32 + Direct2D windows/flyouts via `AppScene`.
#include <nv/host/demo_counter_app.hpp>
#include <nv/host/launch_options.hpp>
#include <nv/host/shell_session.hpp>

#include "DirectModules.hpp"
#include <nv/windows/host_window.hpp>
#include "Hooks.hpp"
#include <nv/windows/window_manager.hpp>
#include "nv_host_modules.generated.h"

#include <nv/os_modules/app_scene_wm_wiring.hpp>
#if defined(NV_ENABLE_COMPANION)
#include <nv/companion/windows/bridge.hpp>
#endif
#ifdef NV_HAS_UPDATER
#include <nv/updater/host.hpp>
#endif

#include <atomic>
#include <iostream>
#include <memory>
#include <optional>
#include <string>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

#if defined(_MSC_VER)
#pragma comment(linker, "/manifestdependency:\"type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'\"")
#endif

namespace {

using nv::host::demo::CounterApp;
using nv::win::NvWinHost;

constexpr UINT WM_APP_HOT_RELOAD = WM_APP + 10u;

std::atomic<HWND> g_main_window{nullptr};
std::atomic<DWORD> g_ui_thread_id{0u};

LRESULT CALLBACK hot_reload_msg_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
  if (msg == WM_APP_HOT_RELOAD) {
    if (auto* hr = reinterpret_cast<nv::host::HotReloadClient*>(::GetWindowLongPtrW(hwnd, GWLP_USERDATA));
        hr != nullptr) {
      (void)hr->drain_on_main_thread();
    }
    return 0;
  }
  return ::DefWindowProcW(hwnd, msg, wp, lp);
}

void print_usage() {
  std::cout << "Usage: nv_windows_shell " << nv::host::kLaunchUsage << "\n"
            << nv::host::kLaunchEnvUsage << "\n";
}

void persist(NvWinHost& host, const nv::host::LaunchOptions& o, const char* trigger) {
  if (o.no_state || host.is_paired()) return;
  if (host.save_state(o.state_path, o.schema_version)) {
    std::cerr << "[nv-windows-shell] saved app state to " << o.state_path
              << " (" << trigger << ")\n";
  }
}

int screenshot(nv::host::LaunchOptions& o) {
  uint32_t px_w = 0u;
  uint32_t px_h = 0u;
  if (!nv::host::resolve_screenshot_px(o.width, o.height, o.scale, px_w, px_h)) {
    std::cerr << "[nv-windows-shell] screenshot size must be 1..16384 px\n";
    return 2;
  }
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  nv::win::NvWinDirectModules direct_modules;
#if !defined(NV_ENABLE_COMPANION)
  if (!o.launch_url.empty()) direct_modules.linking().deliver_incoming_url(o.launch_url);
#endif
  (void)direct_modules.register_all(api, &nv_runtime_register_wire_bridge);
  auto shared_mod = nv::host::load_launch_module(api, o, "nv-windows-shell");

  int rc = 0;
  {
    std::string error;
    const auto host = NvWinHost::create(nv::win::WinHostConfig{.surface_id = 1u,
                                                               .width = static_cast<float>(o.width),
                                                               .height = static_cast<float>(o.height),
                                                               .scale_factor = o.scale},
                                        &error);
    if (host != nullptr) {
      nv::host_modules::register_component_plugins(*host, direct_modules.optional_modules());
    }
    if (host == nullptr) {
      std::cerr << "[nv-windows-shell] " << error << "\n";
      rc = 1;
    } else if (!nv::host::attach_launch_app(*host, o, shared_mod, "nv-windows-shell")) {
      rc = 1;
    } else {
      nv::host::pump_until_paired_ready(*host, !o.pair_uri.empty());
      nv::host::apply_launch_state(*host, o, true, "nv-windows-shell");
      (void)nv::host::apply_launch_props(*host, o, "nv-windows-shell");
      const bool is_bmp =
          o.screenshot_path.size() >= 4u &&
          nv::host::ascii_iequals(std::string_view(o.screenshot_path).substr(o.screenshot_path.size() - 4u), ".bmp");
      const bool rendered = (is_bmp ? nv::win::render_visual_tree_to_bmp : nv::win::render_visual_tree_to_png)(
          host->visual_tree(), host->text_measurer(), px_w, px_h, o.scale, o.screenshot_path, &error);
      if (!rendered) {
        std::cerr << "[nv-windows-shell] screenshot '" << o.screenshot_path
                  << "' failed: " << error << "\n";
        rc = 1;
      } else {
        std::cout << "Rendered " << px_w << "x" << px_h << " to " << o.screenshot_path << "\n";
      }
    }
  }
  shared_mod.reset();
  direct_modules.unregister_all();
  return rc;
}

BOOL WINAPI on_console_ctrl(DWORD) {
  if (HWND w = g_main_window.load(std::memory_order_acquire);
      w != nullptr && ::PostMessageW(w, WM_CLOSE, 0, 0)) {
    return TRUE;
  }
  if (const DWORD tid = g_ui_thread_id.load(std::memory_order_acquire); tid != 0u) {
    (void)::PostThreadMessageW(tid, WM_QUIT, 0, 0);
  }
  return TRUE;
}

int run_window(nv::host::LaunchOptions& o) {
#if defined(NV_ENABLE_COMPANION)
  if (nv::companion::windows::Bridge::try_forward_launch_options(o)) return 0;
#endif
  g_ui_thread_id.store(::GetCurrentThreadId(), std::memory_order_release);
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  HINSTANCE hinst = ::GetModuleHandleW(nullptr);
  nv::win::NvWinDirectModules direct_modules;
#if !defined(NV_ENABLE_COMPANION)
  if (!o.launch_url.empty()) direct_modules.linking().deliver_incoming_url(o.launch_url);
#endif
  (void)direct_modules.register_all(api, &nv_runtime_register_wire_bridge);
  auto shared_mod = nv::host::load_launch_module(api, o, "nv-windows-shell");

  int status = 0;
  {
    nv::win::NvWinWindowManager wm;
    wm.set_window_hooks(nv::win::make_win_shell_window_hooks());
    wm.set_host_initializer([&direct_modules](NvWinHost& h) {
      nv::host_modules::register_component_plugins(h, direct_modules.optional_modules());
    });
    auto& app_scene = direct_modules.app_scene();
    nv::os_modules::wire_snake_wm_to_app_scene(
        app_scene, direct_modules.desktop_menu(), wm,
        [&wm, &o]() {
          if (auto* h = wm.host_for_surface(1u); h != nullptr) persist(*h, o, "quit");
          wm.close_all();
          ::PostQuitMessage(0);
        },
        [&](uint32_t sid, const nv::hybrid::SurfaceOpenSpec& spec,
            const nv::hybrid::ScreenRect& bounds) {
          const auto p = nv::app_scene::to_shell_params(sid, spec, bounds, "NV Windows Host Shell");
          auto ws = nv::app_scene::convert_shell_params<nv::win::WinManagedWindowSpec>(
              p, [](const std::string& t) { return t; });
          ws.always_on_top = p.always_on_top;
          ws.tool_window = p.tool_window;
          ws.material = p.material;
          ws.preferred_edge = p.preferred_edge;
          if (auto* w = wm.open_window(hinst, ws, false, false); w != nullptr) {
            nv::win::attach_win_desktop_menu(*w, direct_modules.desktop_menu());
            (void)nv::host::attach_launch_app(
                w->host(), o, shared_mod, "nv-windows-shell", spec.surfaceKey, spec.initialProps);
            if (ws.intrinsic_sizing) (void)wm.measure_and_resize_flyout(sid, NvWmRect{});
            w->show(SW_SHOW);
          }
        },
        std::function<void(uint32_t)>{});

    app_scene.setAppPresence(
        NvSurfaceToken{0u, 0u}, static_cast<nv::hybrid::AppPresence>(o.presence));

    NvWinHost* root_host = nullptr;
    if (o.presence == 2u || o.presence == 3u) {
      root_host = wm.open_headless_controller(1u);
      if (root_host != nullptr) {
        app_scene.set_headless_wake_callback([&wm]() {
          if (auto* h = wm.host_for_surface(1u); h != nullptr) (void)h->pump();
        });
        root_host->set_wake_poster([&app_scene]() { (void)app_scene.post_headless_wake(); });
      }
    } else {
      auto* win = wm.open_window(
          hinst, nv::win::WinManagedWindowSpec{.surface_id = 1u, .title = "NV Windows Host Shell", .width = o.width, .height = o.height}, false);
      if (win == nullptr) {
        std::cerr << "[nv-windows-shell] creating the window failed\n";
        app_scene.bind_window_manager(nullptr, nullptr);
        g_ui_thread_id.store(0u, std::memory_order_release);
        return 1;
      }
      direct_modules.set_owner_hwnd(win->hwnd());
#if defined(NV_MOD_UPDATER) && NV_MOD_UPDATER
      nv::updater_win::set_owner_hwnd(win->hwnd());
#endif
      nv::win::attach_win_desktop_menu(*win, direct_modules.desktop_menu());
      direct_modules.system_env().notify_theme_changed(false);
      win->set_on_setting_change([&direct_modules](std::string_view p) { direct_modules.system_env().on_setting_change(p); });
      win->set_on_dpi_changed([&direct_modules](uint32_t dpi) { direct_modules.system_env().on_dpi_changed(dpi); });
      g_main_window.store(win->hwnd(), std::memory_order_release); root_host = &win->host();
    }
    app_scene.register_root_surface(o.presence, o.width, o.height, "NV Windows Host Shell", false);

#if defined(NV_ENABLE_COMPANION)
    nv::companion::windows::Bridge companion;
    if (root_host != nullptr) {
      (void)companion.attach_to_shell(hinst, wm, wm.window_for_surface(1u), *root_host, o, direct_modules.desktop_menu());
      if (auto* w1 = wm.window_for_surface(1u); w1 != nullptr) w1->show(SW_SHOWDEFAULT);
    }
#else
    if (root_host != nullptr) {
      const bool loaded = nv::host::attach_launch_app(*root_host, o, shared_mod, "nv-windows-shell", o.presence == 1u ? "main" : "controller");
      if (!loaded) (void)root_host->attach_interface(&CounterApp::get_interface);
      nv::host::apply_launch_state(*root_host, o, loaded, "nv-windows-shell");
      if (loaded) (void)nv::host::apply_launch_props(*root_host, o, "nv-windows-shell");
      if (auto* w1 = wm.window_for_surface(1u); w1 != nullptr) {
        if (root_host->is_paired()) w1->set_title("NV Windows Host Shell (paired: " + o.pair_uri + ")");
        w1->show(SW_SHOWDEFAULT);
      }
      wm.set_should_close_callback([&wm, &o](uint32_t sid) {
        if (sid == 1u) { if (auto* h = wm.host_for_surface(1u); h != nullptr) persist(*h, o, "window-close"); }
        return true;
      });
    }
#endif

    std::atomic<HWND> hr_wake_hwnd{nullptr};
    HWND hr_msg_hwnd = nullptr;
    std::unique_ptr<nv::host::HotReloadClient> hot_reload;
    if (!o.no_ws && !o.ws_url.empty()) {
      WNDCLASSW wc{};
      wc.lpfnWndProc = &hot_reload_msg_wnd_proc;
      wc.hInstance = hinst;
      wc.lpszClassName = L"NvWinHotReloadWake";
      (void)::RegisterClassW(&wc);
      hr_msg_hwnd = ::CreateWindowExW(0, wc.lpszClassName, L"", 0, 0, 0, 0, 0, HWND_MESSAGE, nullptr, hinst, nullptr);
      if (hr_msg_hwnd != nullptr) {
        hr_wake_hwnd.store(hr_msg_hwnd, std::memory_order_release);
        auto cbs = nv::host::make_shell_hot_reload_callbacks(
            shared_mod,
            [&hr_wake_hwnd]() {
              if (HWND hw = hr_wake_hwnd.load(std::memory_order_acquire); hw != nullptr) {
                (void)::PostMessageW(hw, WM_APP_HOT_RELOAD, 0, 0);
              }
            },
            [&wm]() { return wm.active_surface_ids(); },
            [&wm](uint32_t sid) { return wm.host_for_surface(sid); },
            [&wm](uint32_t sid) {
              if (auto* w = wm.window_for_surface(sid); w != nullptr && w->hwnd() != nullptr) {
                (void)::InvalidateRect(w->hwnd(), nullptr, FALSE);
              }
            });
        hot_reload = std::make_unique<nv::host::HotReloadClient>(o.ws_url, "windows", std::move(cbs));
        ::SetWindowLongPtrW(hr_msg_hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(hot_reload.get()));
      }
    }

    (void)::SetConsoleCtrlHandler(&on_console_ctrl, TRUE);
    auto translator = nv::win::make_win_menu_translator(direct_modules.desktop_menu());
#if defined(NV_ENABLE_COMPANION)
    translator = companion.wrap_message_translator(std::move(translator));
#endif
    status = wm.run_message_loop(std::move(translator));
#if defined(NV_ENABLE_COMPANION)
    companion.shutdown();
#endif
    g_main_window.store(nullptr, std::memory_order_release);
    (void)::SetConsoleCtrlHandler(&on_console_ctrl, FALSE);
    hr_wake_hwnd.store(nullptr, std::memory_order_release);
    if (hr_msg_hwnd != nullptr) ::SetWindowLongPtrW(hr_msg_hwnd, GWLP_USERDATA, 0);
    hot_reload.reset();
    if (hr_msg_hwnd != nullptr) ::DestroyWindow(hr_msg_hwnd);
    if (auto* h1 = wm.host_for_surface(1u); h1 != nullptr) h1->set_wake_poster({});
    app_scene.set_headless_wake_callback({}); app_scene.set_callbacks({});
    wm.set_flyout_placement_hooks({}); wm.set_window_hooks({});
    direct_modules.set_owner_hwnd(nullptr); wm.close_all();
#if defined(NV_MOD_UPDATER) && NV_MOD_UPDATER
    nv::updater_win::set_owner_hwnd(nullptr);
#endif
    app_scene.bind_window_manager(nullptr, nullptr);
  }
  g_ui_thread_id.store(0u, std::memory_order_release); shared_mod.reset();
  direct_modules.desktop_menu().shutdown(); direct_modules.unregister_all();
  return status;
}

}  // namespace

int wmain(int argc, wchar_t* argv[]) {
  nv::host::LaunchOptions o;
  std::string error;
  switch (nv::host::parse_launch_args(argc, argv, o, &error)) {
    case nv::host::LaunchParse::Help: print_usage(); return 0;
    case nv::host::LaunchParse::Error: std::cerr << "[nv-windows-shell] " << error << "\n"; print_usage(); return 2;
    case nv::host::LaunchParse::Run: break;
  }
  nv::host::apply_launch_theme_env(o); nv::host::resolve_launch_state(o, "nv-windows-shell-builtin");
#ifdef NV_HAS_UPDATER
  nv::updater::boot_and_log(o.dylib_path, "nv-windows-shell"); nv::host::set_launch_interface_override(&nv::updater::load_ota_app_interface);
#endif
  ::SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); return o.screenshot_path.empty() ? run_window(o) : screenshot(o);
}

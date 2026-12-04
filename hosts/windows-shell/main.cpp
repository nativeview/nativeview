// nve-windows-shell: runs an NVE app (built-in counter demo, a shared `AppModule` cdylib, or a
// paired `nve dev` server) in native Win32 + Direct2D windows/flyouts via `AppScene`.
#include "NveWinDirectModules.hpp"
#include "NveWinHostWindow.hpp"
#include "NveWinShellHooks.hpp"
#include "NveWinWindowManager.hpp"
#include "nve_host_modules.generated.h"

#include <nve/host/demo_counter_app.hpp>
#include <nve/host/launch_options.hpp>
#include <nve/host/shell_session.hpp>
#include <nve/os_modules/app_scene_wm_wiring.hpp>

#include <atomic>
#include <charconv>
#include <chrono>
#include <cmath>
#include <iostream>
#include <optional>
#include <string>
#include <thread>

extern "C" int32_t nve_runtime_register_wire_bridge(
    NveInterfaceId interface_id, uint64_t schema_hash, NveDirectWireBridgeFn bridge_fn);

#if defined(_MSC_VER)
#pragma comment(linker, "/manifestdependency:\"type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'\"")
#endif

namespace {

using nve::host::demo::CounterApp;
using nve::win::NveWinHost;

struct Options : nve::host::LaunchOptions {
  std::string screenshot_path;
  float scale = 1.0f;
};

std::atomic<HWND> g_main_window{nullptr};
std::atomic<DWORD> g_ui_thread_id{0u};

void print_usage() {
  std::cout << "Usage: nve_windows_shell " << nve::host::kLaunchUsage
            << " [--screenshot <out.bmp> [--scale S]]\n"
            << nve::host::kLaunchEnvUsage << "\n";
}

void persist(NveWinHost& host, const Options& o, const char* trigger) {
  if (o.no_state || host.is_paired()) return;
  if (host.save_state(o.state_path, o.schema_version)) {
    std::cerr << "[nve-windows-shell] saved app state to " << o.state_path
              << " (" << trigger << ")\n";
  }
}

int screenshot(Options& o) {
  const NveRuntimeApi* api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
  nve::win::NveWinDirectModules direct_modules;
  if (!o.launch_url.empty()) direct_modules.linking().deliver_incoming_url(o.launch_url);
  (void)direct_modules.register_all(api, &nve_runtime_register_wire_bridge);
  auto shared_mod = nve::host::load_launch_module(api, o, "nve-windows-shell");

  int rc = 0;
  {
    std::string error;
    const auto host = NveWinHost::create(
        nve::win::WinHostConfig{
            .surface_id = 1u,
            .width = static_cast<float>(o.width),
            .height = static_cast<float>(o.height),
            .scale_factor = o.scale,
        },
        &error);
    if (host != nullptr) {
      nve::host_modules::register_component_plugins(*host);
    }
    if (host == nullptr) {
      std::cerr << "[nve-windows-shell] " << error << "\n";
      rc = 1;
    } else if (!nve::host::attach_launch_app(*host, o, shared_mod, "nve-windows-shell")) {
      rc = 1;
    } else {
      const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(2);
      while (host->is_paired() && host->view_count() == 0u &&
             std::chrono::steady_clock::now() < deadline) {
        std::this_thread::sleep_for(std::chrono::milliseconds(10));
        (void)host->pump();
      }
      nve::host::apply_launch_state(*host, o, true, "nve-windows-shell");
      const auto px = [&o](int dips) {
        return static_cast<uint32_t>(std::max(1.0f, std::round(static_cast<float>(dips) * o.scale)));
      };
      if (!nve::win::render_visual_tree_to_bmp(
              host->visual_tree(), host->text_measurer(), px(o.width), px(o.height),
              o.scale, o.screenshot_path, &error)) {
        std::cerr << "[nve-windows-shell] screenshot '" << o.screenshot_path
                  << "' failed: " << error << "\n";
        rc = 1;
      } else {
        std::cout << "Rendered " << px(o.width) << "x" << px(o.height)
                  << " to " << o.screenshot_path << "\n";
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

int run_window(Options& o) {
  g_ui_thread_id.store(::GetCurrentThreadId(), std::memory_order_release);
  const NveRuntimeApi* api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
  HINSTANCE hinst = ::GetModuleHandleW(nullptr);
  nve::win::NveWinDirectModules direct_modules;
  if (!o.launch_url.empty()) direct_modules.linking().deliver_incoming_url(o.launch_url);
  (void)direct_modules.register_all(api, &nve_runtime_register_wire_bridge);
  auto shared_mod = nve::host::load_launch_module(api, o, "nve-windows-shell");

  int status = 0;
  {
    nve::win::NveWinWindowManager wm;
    wm.set_window_hooks(nve::win::make_win_shell_window_hooks());
    wm.set_host_initializer([](NveWinHost& h) { nve::host_modules::register_component_plugins(h); });
    auto& app_scene = direct_modules.app_scene();
    nve::os_modules::wire_snake_wm_to_app_scene(
        app_scene, direct_modules.desktop_menu(), wm,
        [&wm, &o]() {
          if (auto* h = wm.host_for_surface(1u); h != nullptr) persist(*h, o, "quit");
          wm.close_all();
          ::PostQuitMessage(0);
        },
        [&](uint32_t sid, const nve::hybrid::SurfaceOpenSpec& spec,
            const nve::hybrid::ScreenRect& bounds) {
          const auto p = nve::app_scene::to_shell_params(sid, spec, bounds, "NVE Windows Host Shell");
          auto ws = nve::app_scene::convert_shell_params<nve::win::WinManagedWindowSpec>(
              p, [](const std::string& t) { return t; });
          ws.always_on_top = p.always_on_top;
          ws.tool_window = p.tool_window;
          ws.material = p.material;
          ws.preferred_edge = p.preferred_edge;
          if (auto* w = wm.open_window(hinst, ws, false, false); w != nullptr) {
            nve::win::attach_win_desktop_menu(*w, direct_modules.desktop_menu());
            (void)nve::host::attach_launch_app(
                w->host(), o, shared_mod, "nve-windows-shell", spec.surfaceKey, spec.initialProps);
            if (ws.intrinsic_sizing) (void)wm.measure_and_resize_flyout(sid, NveWmRect{});
            w->show(SW_SHOW);
          }
        },
        std::function<void(uint32_t)>{});

    app_scene.setAppPresence(
        NveSurfaceToken{0u, 0u}, static_cast<nve::hybrid::AppPresence>(o.presence));

    NveWinHost* root_host = nullptr;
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
          hinst,
          nve::win::WinManagedWindowSpec{
              .surface_id = 1u,
              .title = "NVE Windows Host Shell",
              .width = o.width,
              .height = o.height,
          },
          false);
      if (win == nullptr) {
        std::cerr << "[nve-windows-shell] creating the window failed\n";
        app_scene.bind_window_manager(nullptr, nullptr);
        g_ui_thread_id.store(0u, std::memory_order_release);
        return 1;
      }
      direct_modules.set_owner_hwnd(win->hwnd());
      nve::win::attach_win_desktop_menu(*win, direct_modules.desktop_menu());
      direct_modules.system_env().notify_theme_changed(false);
      win->set_on_setting_change([&direct_modules](std::string_view p) {
        direct_modules.system_env().on_setting_change(p);
      });
      win->set_on_dpi_changed([&direct_modules](uint32_t dpi) {
        direct_modules.system_env().on_dpi_changed(dpi);
      });
      g_main_window.store(win->hwnd(), std::memory_order_release);
      root_host = &win->host();
    }
    app_scene.register_root_surface(o.presence, o.width, o.height, "NVE Windows Host Shell", false);

    if (root_host != nullptr) {
      const bool loaded = nve::host::attach_launch_app(
          *root_host, o, shared_mod, "nve-windows-shell",
          o.presence == 1u ? "main" : "controller");
      if (!loaded) (void)root_host->attach_interface(&CounterApp::get_interface);
      nve::host::apply_launch_state(*root_host, o, loaded, "nve-windows-shell");
      if (auto* w1 = wm.window_for_surface(1u); w1 != nullptr) {
        if (root_host->is_paired()) {
          w1->set_title("NVE Windows Host Shell (paired: " + o.pair_uri + ")");
        }
        w1->show(SW_SHOWDEFAULT);
      }
      wm.set_should_close_callback([&wm, &o](uint32_t sid) {
        if (sid == 1u) {
          if (auto* h = wm.host_for_surface(1u); h != nullptr) persist(*h, o, "window-close");
        }
        return true;
      });
    }

    (void)::SetConsoleCtrlHandler(&on_console_ctrl, TRUE);
    status = wm.run_message_loop(nve::win::make_win_menu_translator(direct_modules.desktop_menu()));
    g_main_window.store(nullptr, std::memory_order_release);
    (void)::SetConsoleCtrlHandler(&on_console_ctrl, FALSE);
    if (auto* h1 = wm.host_for_surface(1u); h1 != nullptr) h1->set_wake_poster({});
    app_scene.set_headless_wake_callback({});
    app_scene.set_callbacks({});
    wm.set_flyout_placement_hooks({});
    wm.set_window_hooks({});
    direct_modules.set_owner_hwnd(nullptr);
    wm.close_all();
    app_scene.bind_window_manager(nullptr, nullptr);
  }
  g_ui_thread_id.store(0u, std::memory_order_release);
  shared_mod.reset();
  direct_modules.desktop_menu().shutdown();
  direct_modules.unregister_all();
  return status;
}

}  // namespace

int wmain(int argc, wchar_t* argv[]) {
  Options o;
  const nve::host::LaunchExtraFlag extra = [&o](std::string_view flag, const char* value) {
    if (value == nullptr) return 0;
    if (flag == "--screenshot") {
      o.screenshot_path = value;
      return 2;
    }
    if (flag == "--scale") {
      const std::string_view v(value);
      float s = 0.0f;
      const auto [end, ec] = std::from_chars(v.data(), v.data() + v.size(), s);
      if (ec != std::errc() || end != v.data() + v.size() || !std::isfinite(s) || s <= 0.0f) {
        return 0;
      }
      o.scale = s;
      return 2;
    }
    return 0;
  };
  std::string error;
  switch (nve::host::parse_launch_args(argc, argv, o, &error, extra)) {
    case nve::host::LaunchParse::Help:
      print_usage();
      return 0;
    case nve::host::LaunchParse::Error:
      std::cerr << "[nve-windows-shell] " << error << "\n";
      print_usage();
      return 2;
    case nve::host::LaunchParse::Run:
      break;
  }
  nve::host::resolve_launch_state(o, "nve-windows-shell-builtin");
  ::SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
  return o.screenshot_path.empty() ? run_window(o) : screenshot(o);
}

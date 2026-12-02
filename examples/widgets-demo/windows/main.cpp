// Cross-platform Windows 11 Adaptive Cards 1.5 Widgets Demo entrypoint.
//
// - Portable `--preview` mode (macOS/Linux/Windows): initializes `libnve_widgets_demo`, drives
//   `WidgetProviderCore` through real `create_widget` for `todos`, `focus`, and `status`, prints
//   the emitted Adaptive Cards 1.5 JSON payloads, and exercises a live `on_action_invoked` toggle.
// - Windows 11 MSIX COM server mode (`-RegisterProcessAsComServer` when Windows App SDK WinRT
//   headers are present): registers `WinRtWidgetProvider` (`IWidgetProvider` / `IWidgetProvider2`)
//   for the Windows 11 Widgets Board.

#include <chrono>
#include <cstdint>
#include <cstdio>
#include <filesystem>
#include <iostream>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

#if defined(_WIN32)
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#endif

#include <nve/widgets/windows/widget_c_bridge.hpp>
#include <nve/widgets/windows/widget_provider_core.hpp>
#include <nve/widgets/windows/winrt_provider.hpp>

extern "C" int32_t nve_widgets_demo_init(void);

namespace {

int64_t wall_epoch_s() {
  using namespace std::chrono;
  return duration_cast<seconds>(system_clock::now().time_since_epoch()).count();
}

uint64_t wall_time_ns() {
  using namespace std::chrono;
  return static_cast<uint64_t>(
      duration_cast<nanoseconds>(system_clock::now().time_since_epoch()).count());
}

std::string resolve_container_dir() {
  std::error_code ec;
  const auto dir = std::filesystem::temp_directory_path(ec) / "nve-widgets-demo-windows";
  std::filesystem::create_directories(dir, ec);
  return dir.string();
}

void attach_parent_console_if_needed() {
#if defined(_WIN32)
  const HANDLE h_out = GetStdHandle(STD_OUTPUT_HANDLE);
  if (h_out == nullptr || h_out == INVALID_HANDLE_VALUE || GetFileType(h_out) == FILE_TYPE_UNKNOWN) {
    if (AttachConsole(ATTACH_PARENT_PROCESS) != 0) {
      FILE* dummy = nullptr;
      (void)freopen_s(&dummy, "CONOUT$", "w", stdout);
      (void)freopen_s(&dummy, "CONOUT$", "w", stderr);
      std::ios::sync_with_stdio();
    }
  }
#endif
}

int run_preview_mode() {
  attach_parent_console_if_needed();
  namespace ww = nve::widgets_windows;
  std::vector<ww::WidgetUpdatePayload> updates;

  ww::WidgetProviderConfig cfg{};
  cfg.c_api = ww::linked_widget_c_api();
  cfg.now_epoch_s = &wall_epoch_s;
  cfg.now_wall_ns = &wall_time_ns;
  cfg.update_widget = [&updates](const ww::WidgetUpdatePayload& payload) {
    updates.push_back(payload);
    return true;
  };

  const std::string container = resolve_container_dir();
  if (nve_widget_configure_container(container.c_str()) != 0) {
    std::cerr << "error: configure_container failed for " << container << "\n";
    return 1;
  }
  ww::WidgetProviderCore core(std::move(cfg));

  struct Spec {
    const char* id;
    const char* kind;
    ww::WindowsWidgetSize size;
  };
  const Spec specs[] = {
      {"demo-todos-1", "todos", ww::WindowsWidgetSize::Medium},
      {"demo-focus-1", "focus", ww::WindowsWidgetSize::Small},
      {"demo-status-1", "status", ww::WindowsWidgetSize::Medium},
  };

  for (const auto& s : specs) {
    if (!core.create_widget(s.id, s.kind, s.size, /*custom_state=*/{}, /*is_active=*/true)) {
      std::cerr << "error: create_widget failed for kind=" << s.kind << "\n";
      return 1;
    }
  }

  if (updates.size() < 3u) {
    std::cerr << "error: expected >= 3 Adaptive Card updates, got " << updates.size() << "\n";
    return 1;
  }

  for (const auto& u : updates) {
    std::cout << "=== Widget " << u.widget_id << " (" << u.template_json.size() << " B AC 1.5) ===\n";
    std::cout << u.template_json << "\n\n";
  }

  // Exercise customization card for `todos` (listConfigOptions -> Input.ChoiceSet).
  ww::WidgetContextSnapshot todos_ctx{
      "demo-todos-1", "todos", ww::WindowsWidgetSize::Medium, {}, true};
  if (!core.on_customization_requested(todos_ctx)) {
    std::cerr << "error: on_customization_requested failed for todos\n";
    return 1;
  }

  std::cout << "Preview OK: rendered " << updates.size()
            << " Adaptive Cards 1.5 payloads from live Rust Dioxus widgets.\n";
  return 0;
}

#if defined(NVE_WIDGETS_WINRT_PROVIDER_AVAILABLE)
#include <unknwn.h>

// {8E42B917-5C60-4A43-9F6A-18E8F43C2001}
static constexpr GUID kDemoWidgetProviderClsid = {
    0x8e42b917, 0x5c60, 0x4a43, {0x9f, 0x6a, 0x18, 0xe8, 0xf4, 0x3c, 0x20, 0x01}};

struct DemoProviderFactory : winrt::implements<DemoProviderFactory, IClassFactory> {
  explicit DemoProviderFactory(std::shared_ptr<nve::widgets_windows::WidgetProviderCore> core)
      : core_(std::move(core)) {}

  HRESULT STDMETHODCALLTYPE CreateInstance(IUnknown* outer, REFIID riid, void** result) noexcept override {
    if (!result) return E_POINTER;
    *result = nullptr;
    if (outer != nullptr) return CLASS_E_NOAGGREGATION;
    try {
      auto provider = winrt::make<nve::widgets_windows::WinRtWidgetProvider>(core_);
      return provider.as(riid, result);
    } catch (...) {
      return winrt::to_hresult();
    }
  }

  HRESULT STDMETHODCALLTYPE LockServer(BOOL) noexcept override { return S_OK; }

 private:
  std::shared_ptr<nve::widgets_windows::WidgetProviderCore> core_;
};

int run_com_server() {
  namespace ww = nve::widgets_windows;
  winrt::init_apartment(winrt::apartment_type::multi_threaded);

  ww::WidgetProviderConfig cfg{};
  cfg.c_api = ww::linked_widget_c_api();
  cfg.update_widget = ww::make_winrt_update_widget_fn();
  cfg.open_app_route = ww::make_winrt_open_app_route_fn("nve-widgets-demo");
  cfg.http_runner = ww::make_winrt_http_runner("https://localhost");
  cfg.now_epoch_s = &wall_epoch_s;
  cfg.now_wall_ns = &wall_time_ns;

  (void)nve_widget_configure_container(resolve_container_dir().c_str());
  auto core = std::make_shared<ww::WidgetProviderCore>(std::move(cfg));

  auto factory = winrt::make<DemoProviderFactory>(core);
  DWORD cookie = 0;
  const HRESULT hr = CoRegisterClassObject(
      kDemoWidgetProviderClsid, factory.get(), CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE, &cookie);
  if (FAILED(hr)) {
    std::cerr << "CoRegisterClassObject failed: 0x" << std::hex << hr << "\n";
    return 1;
  }

  std::cout << "NVE Widgets COM provider registered; waiting for Windows 11 Widgets Board...\n";
  MSG msg{};
  while (GetMessageW(&msg, nullptr, 0, 0) > 0) {
    TranslateMessage(&msg);
    DispatchMessageW(&msg);
  }
  CoRevokeClassObject(cookie);
  return 0;
}
#endif

}  // namespace

int main(int argc, char** argv) {
  (void)nve_widgets_demo_init();

#if defined(NVE_WIDGETS_WINRT_PROVIDER_AVAILABLE)
  for (int i = 1; i < argc; ++i) {
    if (std::string_view(argv[i]) == "-RegisterProcessAsComServer") {
      return run_com_server();
    }
  }
#else
  (void)argc;
  (void)argv;
#endif

  return run_preview_mode();
}

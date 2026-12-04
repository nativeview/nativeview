// Windows-only live (hidden) host window suite: native EDIT overlays (controlled echo, rejecting
// app, submit, removal), queued wakes, synchronous destruction during EN_CHANGE, WM_GETOBJECT UIA
// + WM_IME_* messages, WM_DPICHANGED single inline rescale, window manager HWNDs, and desktop menu
// hooks / accelerator translator.
#include "nve_host_modules.generated.h"
#include "windows_d2d_offscreen.hpp"

#include "NveWinShellHooks.hpp"
#include "NveWinWindowManager.hpp"

#include <nve/host/demo_counter_app.hpp>

#include <cmath>
#include <memory>
#include <string>
#include <vector>

namespace {

using namespace nve::win;
using namespace nve::win::test;
namespace h = nve::host;

void pump_messages() {
  MSG msg{};
  for (int i = 0; i < 200 && ::PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE); ++i) {
    ::TranslateMessage(&msg);
    ::DispatchMessageW(&msg);
  }
}

void test_window_inputs_and_wakes() {
  constexpr uint32_t kInput = 2u, kNumber = 3u, kLabel = 4u;
  ScriptedApp app;
  app.w.create(1u);
  app.w.create(kInput);
  (void)app.w.set_str(kInput, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, "hi");
  events(app.w, kInput, {NVE_TEXT_INPUT_EVENT_CHANGE, NVE_TEXT_INPUT_EVENT_SUBMIT});
  events(app.w, kInput, {NVE_INTERACTION_EVENT_FOCUS, NVE_INTERACTION_EVENT_BLUR});
  sized(app.w, kInput, 160.0f, 24.0f);
  app.w.create(kNumber);  // keeps digits only: rejects other edits without republishing
  (void)app.w.set_str(kNumber, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, "1");
  events(app.w, kNumber, {NVE_TEXT_INPUT_EVENT_CHANGE});
  sized(app.w, kNumber, 160.0f, 24.0f);
  app.w.create(kLabel);
  (void)app.w.set_str(kLabel, NVE_TABLE_TEXT_DESC, NVE_TABLE_TEXT_TEXT, "initial");
  sized(app.w, kLabel, 160.0f, 24.0f);
  const uint32_t kids[] = {kInput, kNumber, kLabel};
  app.w.set_children(1u, kids);
  std::string number = "1";
  app.on_event = [&number](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (!nve::text_input::is_text_input_event(e.ev, NVE_TEXT_INPUT_EVENT_CHANGE)) return;
    if (e.ev.node == kInput) {
      std::string upper = e.text;
      for (char& c : upper) c = static_cast<char>(c >= 'a' && c <= 'z' ? c - 32 : c);
      (void)a.w.set_str(kInput, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, upper);
      return;
    }
    std::string digits;
    for (const char c : e.text) {
      if (c >= '0' && c <= '9') digits.push_back(c);
    }
    if (digits == number) return;  // rejected
    number = digits;
    (void)a.w.set_str(kNumber, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, number);
  };

  NveWinHostWindow window(WinHostWindowOptions{.title = "test", .width = 320, .height = 200, .quit_on_destroy = false});
  std::string error;
  NVE_CHECK(window.create(::GetModuleHandleW(nullptr), &error));
  nve::host_modules::register_component_plugins(window.host());
  NVE_CHECK(window.host().attach_interface(&ScriptedApp::get_interface));
  pump_messages();
  // An app-side change arrives through a queued wake (covered regardless of NVE_MOD_TEXT_INPUT).
  (void)app.w.set_str(kLabel, NVE_TABLE_TEXT_DESC, NVE_TABLE_TEXT_TEXT, "woke");
  (void)window.host().session().dispatch(ScriptedApp::flush_event(window.surface_id()));
  pump_messages();
  const WinNodeVisual* label_v = window.host().visual_tree().find(kLabel);
  NVE_CHECK(label_v != nullptr && label_v->text == "woke");
#if NVE_MOD_TEXT_INPUT
  HWND edit = nve::text_input_windows::control_for_node(window.host().visual_tree(), kInput);
  HWND digits = nve::text_input_windows::control_for_node(window.host().visual_tree(), kNumber);
  NVE_CHECK(edit != nullptr && nve::text_input_windows::control_text(edit) == "hi" &&
            nve::text_input_windows::control_text(digits) == "1");
  ::SetWindowTextW(edit, L"typed");  // EN_CHANGE -> TextChange -> app echo
  pump_messages();
  NVE_CHECK(app.last(NVE_TABLE_TEXT_INPUT_KEY, NVE_TEXT_INPUT_EVENT_CHANGE)->text == "typed" &&
            app.count(NVE_TABLE_TEXT_INPUT_KEY, NVE_TEXT_INPUT_EVENT_CHANGE, kInput) == 1u);
  const auto snap = nve::text_input_windows::text_input_snapshot(window.host().visual_tree(), kInput);
  NVE_CHECK(nve::text_input_windows::control_text(edit) == "TYPED" && snap && snap->value == "TYPED");
  ::SendMessageW(edit, WM_KEYDOWN, VK_RETURN, 0);
  NVE_CHECK(app.last(NVE_TABLE_TEXT_INPUT_KEY, NVE_TEXT_INPUT_EVENT_SUBMIT)->text == "TYPED");
  // A rejected edit reverts at once; an accepted one stays; write-backs never echo upstream.
  ::SetWindowTextW(digits, L"1a");
  NVE_CHECK(nve::text_input_windows::control_text(digits) == "1" &&
            app.count(NVE_TABLE_TEXT_INPUT_KEY, NVE_TEXT_INPUT_EVENT_CHANGE, kNumber) == 1u);
  ::SetWindowTextW(digits, L"12");
  pump_messages();
  NVE_CHECK(nve::text_input_windows::control_text(digits) == "12" && number == "12" &&
            app.count(NVE_TABLE_TEXT_INPUT_KEY, NVE_TEXT_INPUT_EVENT_CHANGE, kNumber) == 2u);
  // An app-side text-input change arrives through a queued wake.
  (void)app.w.set_str(kInput, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, "from app");
  (void)window.host().session().dispatch(ScriptedApp::flush_event(window.surface_id()));
  pump_messages();
  NVE_CHECK(nve::text_input_windows::control_text(edit) == "from app");
  // Removing the node destroys its control (its EN_KILLFOCUS is not user input).
  ::SetFocus(edit);
  const size_t blurs = app.count(NVE_INTERACTION_EVENT_BLUR, kInput);
  app.w.remove(kInput);
  const uint32_t rest[] = {kNumber, kLabel};
  app.w.set_children(1u, rest);
  (void)window.host().session().dispatch(ScriptedApp::flush_event(window.surface_id()));
  (void)window.host().pump();
  pump_messages();
  NVE_CHECK(nve::text_input_windows::text_input_count(window.host().visual_tree()) == 1u && !::IsWindow(edit) &&
            app.count(NVE_INTERACTION_EVENT_BLUR, kInput) == blurs);
#endif
  window.close();
  pump_messages();
}

void test_window_manager_windows() {
  NveWinWindowManager mgr;
  NveWinHostWindow* a = mgr.open_window(::GetModuleHandleW(nullptr), {.surface_id = 1u, .title = "A"}, false);
  NveWinHostWindow* b = mgr.open_window(::GetModuleHandleW(nullptr), {.surface_id = 2u, .title = "B", .parent_surface_id = 1u, .modal = true}, false);
  NVE_CHECK(a != nullptr && b != nullptr && mgr.window_for_surface(2u) == b && &a->host() == mgr.host_for_surface(1u));
  NVE_CHECK(a->host().attach_interface(&h::demo::CounterApp::get_interface));
  // set_bounds takes the client size in DIPs: the client area matches it at any DPI.
  a->set_bounds(10, 10, 300, 200);
  RECT client{};
  NVE_CHECK(::GetClientRect(a->hwnd(), &client));
  NVE_CHECK(std::abs(static_cast<float>(client.right) / a->dpi_scale() - 300.0f) <= 1.0f);
  ::SendMessageW(b->hwnd(), WM_CLOSE, 0, 0);  // user close: the window manager drops it from WM_DESTROY
  pump_messages();
  NVE_CHECK(mgr.window_count() == 1u && mgr.window_for_surface(2u) == nullptr);
  NVE_CHECK(mgr.request_close(1u) && mgr.window_count() == 0u && mgr.quit_posted());
  MSG quit{};
  (void)::PeekMessageW(&quit, nullptr, WM_QUIT, WM_QUIT, PM_REMOVE);  // swallow the manager's WM_QUIT
}

/// Minimal C ABI app with one text input (node 2) that emits an outbound custom event on
/// `NVE_TEXT_INPUT_EVENT_CHANGE`, so the host's event sink can destroy the `NveWinHostWindow` mid-`EN_CHANGE`.
struct CloseOnEditApp {
  static constexpr uint32_t kInput = 2u;
  h::Nve2Writer w;
  h::OwnedEvents queued;
  h::OwnedEvents drained;
  uint32_t surface_id = 1u;

  static NveAppHandle create(uint32_t sid) {
    auto* app = new CloseOnEditApp();
    app->surface_id = sid;
    app->w.create(1u);
    app->w.create(kInput);
    (void)app->w.set_str(kInput, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, "open");
    events(app->w, kInput, {NVE_TEXT_INPUT_EVENT_CHANGE});
    sized(app->w, kInput, 160.0f, 24.0f);
    const uint32_t kids[] = {kInput};
    app->w.set_children(1u, kids);
    return app;
  }
  static void destroy(NveAppHandle handle) { delete static_cast<CloseOnEditApp*>(handle); }
  static NveBufferSlice render(NveAppHandle handle, uint64_t frame_id) {
    auto* app = static_cast<CloseOnEditApp*>(handle);
    if (!app->w.pending()) return NveBufferSlice{nullptr, 0u};
    const std::span<const uint8_t> frame = app->w.finish(frame_id);
    return NveBufferSlice{frame.data(), frame.size()};
  }
  static uint32_t dispatch_events(NveAppHandle handle, NveEventBatch batch) {
    auto* app = static_cast<CloseOnEditApp*>(handle);
    for (const NveEvent& e : h::batch_events(batch)) {
      if (e.table == NVE_TABLE_TEXT_INPUT_KEY && e.event == NVE_TEXT_INPUT_EVENT_CHANGE && e.node == kInput) {
        (void)app->queued.push_custom(app->surface_id, kInput, 0u, "close", {});
      }
    }
    return 0u;
  }
  static uint32_t set_props(NveAppHandle, const NveMapEntry*, uint32_t) { return 0u; }
  static NveEventBatch drain_emitted_events(NveAppHandle handle) {
    auto* app = static_cast<CloseOnEditApp*>(handle);
    app->drained = std::move(app->queued);
    app->queued.clear();
    return app->drained.batch();
  }
  static const void* get_interface(uint32_t iface) {
    static const NveSurfaceApi kSurface{&create, &destroy, &render, &dispatch_events};
    static const NveComponentApi kComp{&set_props, &drain_emitted_events};
    if (iface == NVE_IFACE_SURFACE) return &kSurface;
    if (iface == NVE_IFACE_COMPONENT) return &kComp;
    return nullptr;
  }
};

/// Destroying the owning `NveWinHostWindow` synchronously inside an `EN_CHANGE` dispatch must not
/// use-after-free the `text-input` component when `dispatch_controlled_edit` queries the answer.
void test_destroy_window_during_en_change_dispatch() {
#if !NVE_MOD_TEXT_INPUT
  return;
#else
  auto window = std::make_unique<NveWinHostWindow>(
      WinHostWindowOptions{.title = "uaf-guard", .width = 320, .height = 200, .quit_on_destroy = false});
  std::string error;
  NVE_CHECK(window->create(::GetModuleHandleW(nullptr), &error));
  nve::host_modules::register_component_plugins(window->host());
  bool destroyed_in_callback = false;
  window->host().set_event_callback([&](NveEventBatch batch) {
    if (!h::batch_events(batch).empty() && window != nullptr) {
      destroyed_in_callback = true;
      window.reset();
    }
  });
  NVE_CHECK(window->host().attach_interface(&CloseOnEditApp::get_interface));
  pump_messages();
  HWND edit = nve::text_input_windows::control_for_node(window->host().visual_tree(), CloseOnEditApp::kInput);
  NVE_CHECK(edit != nullptr && ::IsWindow(edit));
  // Raises EN_CHANGE synchronously -> event sink destroys `window` mid-dispatch.
  ::SetWindowTextW(edit, L"close");
  pump_messages();
  NVE_CHECK(destroyed_in_callback && window == nullptr && !::IsWindow(edit));
#endif
}

/// Exercises `WM_GETOBJECT` (UIA root + `OBJID_CLIENT` + `OBJID_SYSMENU`) and `WM_IME_*` message
/// handling on a live Win32 `NveWinHostWindow` (including async UIA action draining).
void test_window_uia_and_ime_messages() {
  constexpr uint32_t kInput = 2u;
  constexpr uint32_t kBtn = 3u;
  ScriptedApp app;
  app.w.create(1u);
  app.w.create(kInput);
  (void)app.w.set_str(kInput, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, "init");
  events(app.w, kInput,
         {NVE_TEXT_INPUT_EVENT_CHANGE, NVE_TEXT_INPUT_EVENT_COMPOSITION_START,
          NVE_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, NVE_TEXT_INPUT_EVENT_COMPOSITION_END});
  sized(app.w, kInput, 160.0f, 24.0f);
  app.w.create(kBtn);
  sized(app.w, kBtn, 100.0f, 28.0f);
  events(app.w, kBtn, {NVE_INTERACTION_EVENT_PRESS, NVE_INTERACTION_EVENT_FOCUS, NVE_INTERACTION_EVENT_KEY_DOWN});
  const uint32_t kids[] = {kInput, kBtn};
  app.w.set_children(1u, kids);

  NveWinHostWindow window(WinHostWindowOptions{.title = "uia-ime", .width = 320, .height = 200, .quit_on_destroy = false},
                          make_win_shell_window_hooks());
  std::string error;
  NVE_CHECK(window.create(::GetModuleHandleW(nullptr), &error));
  nve::host_modules::register_component_plugins(window.host());
  NVE_CHECK(window.host().attach_interface(&ScriptedApp::get_interface));
  pump_messages();

  // `WM_GETOBJECT` with UiaRootObjectId (-25) activates the UIA provider; OBJID_SYSMENU (-1) falls through.
  const LRESULT uia_res = ::SendMessageW(window.hwnd(), WM_GETOBJECT, 0, static_cast<LPARAM>(-25));
  NVE_CHECK(uia_res != 0);
  (void)::SendMessageW(window.hwnd(), WM_GETOBJECT, 0, static_cast<LPARAM>(-4));
  (void)::SendMessageW(window.hwnd(), WM_GETOBJECT, 0, static_cast<LPARAM>(-1));

#if NVE_MOD_TEXT_INPUT
  // Child EDIT focus keeps top-level window focus intact; IME messages emit Start/End cleanly.
  HWND edit = nve::text_input_windows::control_for_node(window.host().visual_tree(), kInput);
  NVE_CHECK(edit != nullptr);
  ::SendMessageW(edit, WM_IME_STARTCOMPOSITION, 0, 0);
  ::SendMessageW(edit, WM_IME_ENDCOMPOSITION, 0, 0);
  pump_messages();
  NVE_CHECK(app.count(NVE_TABLE_TEXT_INPUT_KEY, NVE_TEXT_INPUT_EVENT_COMPOSITION_START, kInput) == 1u);
  NVE_CHECK(app.count(NVE_TABLE_TEXT_INPUT_KEY, NVE_TEXT_INPUT_EVENT_COMPOSITION_END, kInput) == 1u);
#endif

  window.close();
  pump_messages();
}

WNDPROC g_dpi_orig_proc = nullptr;
NveWinHostWindow* g_dpi_window = nullptr;
std::vector<float> g_nested_size_widths;  // host logical width right after each nested WM_SIZE

LRESULT CALLBACK dpi_probe_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam) {
  const LRESULT r = ::CallWindowProcW(g_dpi_orig_proc, hwnd, msg, wparam, lparam);
  if (msg == WM_SIZE && g_dpi_window != nullptr) g_nested_size_widths.push_back(g_dpi_window->host().config().width);
  return r;
}

[[maybe_unused]] int edit_font_height(HWND edit) {
  LOGFONTW lf{};
  const auto font = reinterpret_cast<HFONT>(::SendMessageW(edit, WM_GETFONT, 0, 0));
  return font != nullptr && ::GetObjectW(font, sizeof(lf), &lf) == sizeof(lf) ? std::abs(lf.lfHeight) : 0;
}

/// Synthetic `WM_DPICHANGED` (DPI and suggested rect doubled; the real `GetDpiForWindow` stays
/// unchanged): the nested `WM_SIZE` from `SetWindowPos` must not lay out at the stale DPI, the
/// surface and EDIT fonts follow the message's DPI once, inline, and no redundant
/// `WM_APP_SYNC_NATIVE_VIEWS` (which would resync at the stale DPI) is left queued.
void test_wm_dpichanged_syncs_once_at_the_new_scale() {
  constexpr uint32_t kInput = 2u;
  ScriptedApp app;
  app.w.create(1u);
  app.w.create(kInput);
  (void)app.w.set_str(kInput, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, "dpi");
  sized(app.w, kInput, 160.0f, 24.0f);
  const uint32_t kids[] = {kInput};
  app.w.set_children(1u, kids);
  NveWinHostWindow window(WinHostWindowOptions{.title = "dpi", .width = 320, .height = 200, .quit_on_destroy = false});
  std::string error;
  NVE_CHECK(window.create(::GetModuleHandleW(nullptr), &error));
  nve::host_modules::register_component_plugins(window.host());
  NVE_CHECK(window.host().attach_interface(&ScriptedApp::get_interface));
  pump_messages();
  const float s0 = window.host().config().scale_factor;
  const float w0 = window.host().config().width;
#if NVE_MOD_TEXT_INPUT
  HWND edit = nve::text_input_windows::control_for_node(window.host().visual_tree(), kInput);
  const int font0 = edit_font_height(edit);
  NVE_CHECK(edit != nullptr && font0 > 0);
#endif

  RECT rc{};
  NVE_CHECK(::GetWindowRect(window.hwnd(), &rc));
  const RECT suggested{rc.left, rc.top, rc.left + 2 * (rc.right - rc.left), rc.top + 2 * (rc.bottom - rc.top)};
  const auto dpi2 = static_cast<UINT>(std::lround(192.0f * s0));
  uint32_t reported_dpi = 0u;
  window.set_on_dpi_changed([&reported_dpi](uint32_t dpi) { reported_dpi = dpi; });
  g_dpi_window = &window;
  g_nested_size_widths.clear();
  g_dpi_orig_proc = reinterpret_cast<WNDPROC>(
      ::SetWindowLongPtrW(window.hwnd(), GWLP_WNDPROC, reinterpret_cast<LONG_PTR>(&dpi_probe_proc)));
  ::SendMessageW(window.hwnd(), WM_DPICHANGED, MAKEWPARAM(dpi2, dpi2), reinterpret_cast<LPARAM>(&suggested));
  (void)::SetWindowLongPtrW(window.hwnd(), GWLP_WNDPROC, reinterpret_cast<LONG_PTR>(g_dpi_orig_proc));
  g_dpi_window = nullptr;

  // Nested WM_SIZE arrived but was suppressed: an unsuppressed sync would lay the doubled pixel
  // extent out at the stale scale (logical width ~2x).
  NVE_CHECK(!g_nested_size_widths.empty());
  for (const float w : g_nested_size_widths) NVE_CHECK(w < w0 * 1.5f);
  RECT client{};
  NVE_CHECK(::GetClientRect(window.hwnd(), &client));
  const WinHostConfig& c = window.host().config();
  NVE_CHECK(std::fabs(c.scale_factor - 2.0f * s0) < 1e-3f && reported_dpi == dpi2);
  NVE_CHECK(std::fabs(c.width - static_cast<float>(client.right) / c.scale_factor) < 1.0f);
#if NVE_MOD_TEXT_INPUT
  NVE_CHECK(std::abs(edit_font_height(edit) - 2 * font0) <= 2);  // rescaled inline at the new DPI
#endif
  MSG queued{};
  NVE_CHECK(!::PeekMessageW(&queued, window.hwnd(), WM_APP_SYNC_NATIVE_VIEWS, WM_APP_SYNC_NATIVE_VIEWS, PM_NOREMOVE));
  window.close();
  pump_messages();
}

/// Exercises `attach_win_desktop_menu` (pre-create + re-attach + WM_COMMAND + teardown) and
/// `make_win_menu_translator` on a live hidden Win32 window.
void test_desktop_menu_hooks_and_translator() {
  nve::desktop_menu::WinDesktopMenuHost menu_a;
  nve::desktop_menu::WinDesktopMenuHost menu_b;
  auto window = std::make_unique<NveWinHostWindow>(
      WinHostWindowOptions{.title = "menu-hooks", .width = 240, .height = 160, .surface_id = 41u, .quit_on_destroy = false});
  // Safe pre-create attach: binds automatically when `create()` builds the HWND.
  attach_win_desktop_menu(*window, menu_a);
  std::string error;
  NVE_CHECK(window->create(::GetModuleHandleW(nullptr), &error));
  // Safe re-attach: unbinds `menu_a` cleanly before binding `menu_b`.
  attach_win_desktop_menu(*window, menu_b);
  // Pre-dispatch accelerator translator handles null and unbound HWNDs cleanly.
  auto translator = make_win_menu_translator(menu_b);
  MSG msg{};
  NVE_CHECK(!translator(msg));
  msg.hwnd = window->hwnd();
  msg.message = WM_KEYDOWN;
  msg.wParam = 'A';
  NVE_CHECK(!translator(msg));
  // Unhandled WM_COMMAND and custom >= WM_USER messages fall through cleanly; WM_COMMAND destroying
  // the window synchronously must not UAF `this`.
  ::SendMessageW(window->hwnd(), WM_COMMAND, MAKEWPARAM(9999, 0), 0);
  ::SendMessageW(window->hwnd(), WM_APP + 77u, 0, 0);
  bool destroyed = false;
  window->set_message_hook([&](uint32_t, HWND, UINT m, WPARAM, LPARAM, LRESULT*) -> bool {
    if (m == WM_COMMAND) {
      destroyed = true;
      window.reset();
    }
    return false;
  });
  ::SendMessageW(msg.hwnd, WM_COMMAND, MAKEWPARAM(1234, 0), 0);
  NVE_CHECK(destroyed && window == nullptr);
  pump_messages();
  menu_a.shutdown();
  menu_b.shutdown();
}

}  // namespace

void nve_test_win_window_hooks() {
  test_window_inputs_and_wakes();
  test_destroy_window_during_en_change_dispatch();
  test_window_uia_and_ime_messages();
  test_wm_dpichanged_syncs_once_at_the_new_scale();
  test_window_manager_windows();
  test_desktop_menu_hooks_and_translator();
}

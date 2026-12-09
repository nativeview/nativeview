// Windows-only live (hidden) host window suite: native EDIT overlays (controlled echo, rejecting
// app, submit, removal), queued wakes, synchronous destruction during EN_CHANGE, WM_GETOBJECT UIA
// + WM_IME_* messages, WM_DPICHANGED single inline rescale, window manager HWNDs, and desktop menu
// hooks / accelerator translator.
#include "nv_host_modules.generated.h"
#include "d2d_offscreen.hpp"

#include "../Hooks.hpp"
#include <nv/windows/window_manager.hpp>

#include <nv/host/demo_counter_app.hpp>
#if NV_MOD_NATIVE_COMPONENT
#include <nv/host/bin_codec.hpp>
#include <nv/native_component/windows/core.hpp>
#endif

#include <cmath>
#include <memory>
#include <string>
#include <vector>

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;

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
  (void)app.w.set_str(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "hi");
  events(app.w, kInput, {NV_TEXT_INPUT_EVENT_CHANGE, NV_TEXT_INPUT_EVENT_SUBMIT});
  events(app.w, kInput, {NV_INTERACTION_EVENT_FOCUS, NV_INTERACTION_EVENT_BLUR});
  sized(app.w, kInput, 160.0f, 24.0f);
  app.w.create(kNumber);  // keeps digits only: rejects other edits without republishing
  (void)app.w.set_str(kNumber, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "1");
  events(app.w, kNumber, {NV_TEXT_INPUT_EVENT_CHANGE});
  sized(app.w, kNumber, 160.0f, 24.0f);
  app.w.create(kLabel);
  (void)app.w.set_str(kLabel, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "initial");
  sized(app.w, kLabel, 160.0f, 24.0f);
  const uint32_t kids[] = {kInput, kNumber, kLabel};
  app.w.set_children(1u, kids);
  std::string number = "1";
  app.on_event = [&number](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (!nv::text_input::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE)) return;
    if (e.ev.node == kInput) {
      std::string upper = e.text;
      for (char& c : upper) c = static_cast<char>(c >= 'a' && c <= 'z' ? c - 32 : c);
      (void)a.w.set_str(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, upper);
      return;
    }
    std::string digits;
    for (const char c : e.text) {
      if (c >= '0' && c <= '9') digits.push_back(c);
    }
    if (digits == number) return;  // rejected
    number = digits;
    (void)a.w.set_str(kNumber, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, number);
  };

  NvWinHostWindow window(WinHostWindowOptions{.title = "test", .width = 320, .height = 200, .quit_on_destroy = false});
  std::string error;
  NV_CHECK(window.create(::GetModuleHandleW(nullptr), &error));
  nv::host_modules::register_component_plugins(window.host());
  NV_CHECK(window.host().attach_interface(&ScriptedApp::get_interface));
  pump_messages();
  // An app-side change arrives through a queued wake (covered regardless of NV_MOD_TEXT_INPUT).
  (void)app.w.set_str(kLabel, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "woke");
  (void)window.host().session().dispatch(ScriptedApp::flush_event(window.surface_id()));
  pump_messages();
  const WinNodeVisual* label_v = window.host().visual_tree().find(kLabel);
  NV_CHECK(label_v != nullptr && label_v->text == "woke");
#if NV_MOD_TEXT_INPUT
  HWND edit = nv::text_input_windows::control_for_node(window.host().visual_tree(), kInput);
  HWND digits = nv::text_input_windows::control_for_node(window.host().visual_tree(), kNumber);
  NV_CHECK(edit != nullptr && nv::text_input_windows::control_text(edit) == "hi" &&
            nv::text_input_windows::control_text(digits) == "1");
  ::SetWindowTextW(edit, L"typed");  // EN_CHANGE -> TextChange -> app echo
  pump_messages();
  NV_CHECK(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "typed" &&
            app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kInput) == 1u);
  const auto snap = nv::text_input_windows::text_input_snapshot(window.host().visual_tree(), kInput);
  NV_CHECK(nv::text_input_windows::control_text(edit) == "TYPED" && snap && snap->value == "TYPED");
  ::SendMessageW(edit, WM_KEYDOWN, VK_RETURN, 0);
  NV_CHECK(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SUBMIT)->text == "TYPED");
  // A rejected edit reverts at once; an accepted one stays; write-backs never echo upstream.
  ::SetWindowTextW(digits, L"1a");
  NV_CHECK(nv::text_input_windows::control_text(digits) == "1" &&
            app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kNumber) == 1u);
  ::SetWindowTextW(digits, L"12");
  pump_messages();
  NV_CHECK(nv::text_input_windows::control_text(digits) == "12" && number == "12" &&
            app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kNumber) == 2u);
  // An app-side text-input change arrives through a queued wake.
  (void)app.w.set_str(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "from app");
  (void)window.host().session().dispatch(ScriptedApp::flush_event(window.surface_id()));
  pump_messages();
  NV_CHECK(nv::text_input_windows::control_text(edit) == "from app");
  // Removing the node destroys its control (its EN_KILLFOCUS is not user input).
  ::SetFocus(edit);
  const size_t blurs = app.count(NV_INTERACTION_EVENT_BLUR, kInput);
  app.w.remove(kInput);
  const uint32_t rest[] = {kNumber, kLabel};
  app.w.set_children(1u, rest);
  (void)window.host().session().dispatch(ScriptedApp::flush_event(window.surface_id()));
  (void)window.host().pump();
  pump_messages();
  NV_CHECK(nv::text_input_windows::text_input_count(window.host().visual_tree()) == 1u && !::IsWindow(edit) &&
            app.count(NV_INTERACTION_EVENT_BLUR, kInput) == blurs);
#endif
  window.close();
  pump_messages();
}

void test_window_manager_windows() {
  NvWinWindowManager mgr;
  NvWinHostWindow* a = mgr.open_window(::GetModuleHandleW(nullptr), {.surface_id = 1u, .title = "A"}, false);
  NvWinHostWindow* b = mgr.open_window(::GetModuleHandleW(nullptr), {.surface_id = 2u, .title = "B", .parent_surface_id = 1u, .modal = true}, false);
  NV_CHECK(a != nullptr && b != nullptr && mgr.window_for_surface(2u) == b && &a->host() == mgr.host_for_surface(1u));
  NV_CHECK(a->host().attach_interface(&h::demo::CounterApp::get_interface));
  // set_bounds takes the client size in DIPs: the client area matches it at any DPI.
  a->set_bounds(10, 10, 300, 200);
  RECT client{};
  NV_CHECK(::GetClientRect(a->hwnd(), &client));
  NV_CHECK(std::abs(static_cast<float>(client.right) / a->dpi_scale() - 300.0f) <= 1.0f);
  ::SendMessageW(b->hwnd(), WM_CLOSE, 0, 0);  // user close: the window manager drops it from WM_DESTROY
  pump_messages();
  NV_CHECK(mgr.window_count() == 1u && mgr.window_for_surface(2u) == nullptr);
  NV_CHECK(mgr.request_close(1u) && mgr.window_count() == 0u && mgr.quit_posted());
  MSG quit{};
  (void)::PeekMessageW(&quit, nullptr, WM_QUIT, WM_QUIT, PM_REMOVE);  // swallow the manager's WM_QUIT
}

/// Minimal C ABI app with one text input (node 2) that emits an outbound custom event on
/// `NV_TEXT_INPUT_EVENT_CHANGE`, so the host's event sink can destroy the `NvWinHostWindow` mid-`EN_CHANGE`.
struct CloseOnEditApp {
  static constexpr uint32_t kInput = 2u;
  h::Nv02Writer w;
  h::OwnedEvents queued;
  h::OwnedEvents drained;
  uint32_t surface_id = 1u;

  static NvAppHandle create(uint32_t sid) {
    auto* app = new CloseOnEditApp();
    app->surface_id = sid;
    app->w.create(1u);
    app->w.create(kInput);
    (void)app->w.set_str(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "open");
    events(app->w, kInput, {NV_TEXT_INPUT_EVENT_CHANGE});
    sized(app->w, kInput, 160.0f, 24.0f);
    const uint32_t kids[] = {kInput};
    app->w.set_children(1u, kids);
    return app;
  }
  static void destroy(NvAppHandle handle) { delete static_cast<CloseOnEditApp*>(handle); }
  static NvBufferSlice render(NvAppHandle handle, uint64_t frame_id) {
    auto* app = static_cast<CloseOnEditApp*>(handle);
    if (!app->w.pending()) return NvBufferSlice{nullptr, 0u};
    const std::span<const uint8_t> frame = app->w.finish(frame_id);
    return NvBufferSlice{frame.data(), frame.size()};
  }
  static uint32_t dispatch_events(NvAppHandle handle, NvEventBatch batch) {
    auto* app = static_cast<CloseOnEditApp*>(handle);
    for (const NvEvent& e : h::batch_events(batch)) {
      if (e.table == NV_TABLE_TEXT_INPUT_KEY && e.event == NV_TEXT_INPUT_EVENT_CHANGE && e.node == kInput) {
        (void)app->queued.push_custom(app->surface_id, kInput, 0u, "close", {});
      }
    }
    return 0u;
  }
  static uint32_t set_props(NvAppHandle, const NvMapEntry*, uint32_t) { return 0u; }
  static NvEventBatch drain_emitted_events(NvAppHandle handle) {
    auto* app = static_cast<CloseOnEditApp*>(handle);
    app->drained = std::move(app->queued);
    app->queued.clear();
    return app->drained.batch();
  }
  static const void* get_interface(uint32_t iface) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch_events, nullptr, nullptr};
    static const NvComponentApi kComp{&set_props, &drain_emitted_events};
    if (iface == NV_IFACE_SURFACE) return &kSurface;
    if (iface == NV_IFACE_COMPONENT) return &kComp;
    return nullptr;
  }
};

/// Destroying the owning `NvWinHostWindow` synchronously inside an `EN_CHANGE` dispatch must not
/// use-after-free the `text-input` component when `dispatch_controlled_edit` queries the answer.
void test_destroy_window_during_en_change_dispatch() {
#if !NV_MOD_TEXT_INPUT
  return;
#else
  auto window = std::make_unique<NvWinHostWindow>(
      WinHostWindowOptions{.title = "uaf-guard", .width = 320, .height = 200, .quit_on_destroy = false});
  std::string error;
  NV_CHECK(window->create(::GetModuleHandleW(nullptr), &error));
  nv::host_modules::register_component_plugins(window->host());
  bool destroyed_in_callback = false;
  window->host().set_event_callback([&](NvEventBatch batch) {
    if (!h::batch_events(batch).empty() && window != nullptr) {
      destroyed_in_callback = true;
      window.reset();
    }
  });
  NV_CHECK(window->host().attach_interface(&CloseOnEditApp::get_interface));
  pump_messages();
  HWND edit = nv::text_input_windows::control_for_node(window->host().visual_tree(), CloseOnEditApp::kInput);
  NV_CHECK(edit != nullptr && ::IsWindow(edit));
  // Raises EN_CHANGE synchronously -> event sink destroys `window` mid-dispatch.
  ::SetWindowTextW(edit, L"close");
  pump_messages();
  NV_CHECK(destroyed_in_callback && window == nullptr && !::IsWindow(edit));
#endif
}

/// Exercises `WM_GETOBJECT` (UIA root + `OBJID_CLIENT` + `OBJID_SYSMENU`) and `WM_IME_*` message
/// handling on a live Win32 `NvWinHostWindow` (including async UIA action draining).
void test_window_uia_and_ime_messages() {
  constexpr uint32_t kInput = 2u;
  constexpr uint32_t kBtn = 3u;
  ScriptedApp app;
  app.w.create(1u);
  app.w.create(kInput);
  (void)app.w.set_str(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "init");
  events(app.w, kInput,
         {NV_TEXT_INPUT_EVENT_CHANGE, NV_TEXT_INPUT_EVENT_COMPOSITION_START,
          NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, NV_TEXT_INPUT_EVENT_COMPOSITION_END});
  sized(app.w, kInput, 160.0f, 24.0f);
  app.w.create(kBtn);
  sized(app.w, kBtn, 100.0f, 28.0f);
  events(app.w, kBtn, {NV_INTERACTION_EVENT_PRESS, NV_INTERACTION_EVENT_FOCUS, NV_INTERACTION_EVENT_KEY_DOWN});
  const uint32_t kids[] = {kInput, kBtn};
  app.w.set_children(1u, kids);

  NvWinHostWindow window(WinHostWindowOptions{.title = "uia-ime", .width = 320, .height = 200, .quit_on_destroy = false},
                          make_win_shell_window_hooks());
  std::string error;
  NV_CHECK(window.create(::GetModuleHandleW(nullptr), &error));
  nv::host_modules::register_component_plugins(window.host());
  NV_CHECK(window.host().attach_interface(&ScriptedApp::get_interface));
  pump_messages();

  // `WM_GETOBJECT` with UiaRootObjectId (-25) activates the UIA provider; OBJID_SYSMENU (-1) falls through.
  const LRESULT uia_res = ::SendMessageW(window.hwnd(), WM_GETOBJECT, 0, static_cast<LPARAM>(-25));
  NV_CHECK(uia_res != 0);
  (void)::SendMessageW(window.hwnd(), WM_GETOBJECT, 0, static_cast<LPARAM>(-4));
  (void)::SendMessageW(window.hwnd(), WM_GETOBJECT, 0, static_cast<LPARAM>(-1));

#if NV_MOD_TEXT_INPUT
  // Child EDIT focus keeps top-level window focus intact; IME messages emit Start/End cleanly.
  HWND edit = nv::text_input_windows::control_for_node(window.host().visual_tree(), kInput);
  NV_CHECK(edit != nullptr);
  ::SendMessageW(edit, WM_IME_STARTCOMPOSITION, 0, 0);
  ::SendMessageW(edit, WM_IME_ENDCOMPOSITION, 0, 0);
  pump_messages();
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_START, kInput) == 1u);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kInput) == 1u);
#endif

  window.close();
  pump_messages();
}

WNDPROC g_dpi_orig_proc = nullptr;
NvWinHostWindow* g_dpi_window = nullptr;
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
  (void)app.w.set_str(kInput, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "dpi");
  sized(app.w, kInput, 160.0f, 24.0f);
  const uint32_t kids[] = {kInput};
  app.w.set_children(1u, kids);
  NvWinHostWindow window(WinHostWindowOptions{.title = "dpi", .width = 320, .height = 200, .quit_on_destroy = false});
  std::string error;
  NV_CHECK(window.create(::GetModuleHandleW(nullptr), &error));
  nv::host_modules::register_component_plugins(window.host());
  NV_CHECK(window.host().attach_interface(&ScriptedApp::get_interface));
  pump_messages();
  const float s0 = window.host().config().scale_factor;
  const float w0 = window.host().config().width;
#if NV_MOD_TEXT_INPUT
  HWND edit = nv::text_input_windows::control_for_node(window.host().visual_tree(), kInput);
  const int font0 = edit_font_height(edit);
  NV_CHECK(edit != nullptr && font0 > 0);
#endif

  RECT rc{};
  NV_CHECK(::GetWindowRect(window.hwnd(), &rc));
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
  NV_CHECK(!g_nested_size_widths.empty());
  for (const float w : g_nested_size_widths) NV_CHECK(w < w0 * 1.5f);
  RECT client{};
  NV_CHECK(::GetClientRect(window.hwnd(), &client));
  const WinHostConfig& c = window.host().config();
  NV_CHECK(std::fabs(c.scale_factor - 2.0f * s0) < 1e-3f && reported_dpi == dpi2);
  NV_CHECK(std::fabs(c.width - static_cast<float>(client.right) / c.scale_factor) < 1.0f);
#if NV_MOD_TEXT_INPUT
  NV_CHECK(std::abs(edit_font_height(edit) - 2 * font0) <= 2);  // rescaled inline at the new DPI
#endif
  MSG queued{};
  NV_CHECK(!::PeekMessageW(&queued, window.hwnd(), WM_APP_SYNC_NATIVE_VIEWS, WM_APP_SYNC_NATIVE_VIEWS, PM_NOREMOVE));
  window.close();
  pump_messages();
}

/// Exercises `attach_win_desktop_menu` (pre-create + re-attach + WM_COMMAND + teardown) and
/// `make_win_menu_translator` on a live hidden Win32 window.
void test_desktop_menu_hooks_and_translator() {
  nv::desktop_menu::WinDesktopMenuHost menu_a;
  nv::desktop_menu::WinDesktopMenuHost menu_b;
  auto window = std::make_unique<NvWinHostWindow>(
      WinHostWindowOptions{.title = "menu-hooks", .width = 240, .height = 160, .surface_id = 41u, .quit_on_destroy = false});
  // Safe pre-create attach: binds automatically when `create()` builds the HWND.
  attach_win_desktop_menu(*window, menu_a);
  std::string error;
  NV_CHECK(window->create(::GetModuleHandleW(nullptr), &error));
  // Safe re-attach: unbinds `menu_a` cleanly before binding `menu_b`.
  attach_win_desktop_menu(*window, menu_b);
  // Pre-dispatch accelerator translator handles null and unbound HWNDs cleanly.
  auto translator = make_win_menu_translator(menu_b);
  MSG msg{};
  NV_CHECK(!translator(msg));
  msg.hwnd = window->hwnd();
  msg.message = WM_KEYDOWN;
  msg.wParam = 'A';
  NV_CHECK(!translator(msg));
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
  NV_CHECK(destroyed && window == nullptr);
  pump_messages();
  menu_a.shutdown();
  menu_b.shutdown();
}

#if NV_MOD_NATIVE_COMPONENT
/// Exercises `packages/modules/native-component/windows` live on Win32: registered factory child
/// HWND creation/update/emit, `WinNativeChildHook` frame placement, `STATIC` placeholder for an
/// unregistered component name, and `::DestroyWindow` on unmount.
void test_native_component_hwnd_lifecycle() {
  struct TestFactory final : nv::native_component_windows::Factory {
    HWND created = nullptr;
    int updates = 0;
    int releases = 0;
    std::string last_title;
    nv::native_component::Emit emit;

    static std::string decode_title(std::span<const uint8_t> props) {
      h::BinReader r(props);
      const auto mark = r.begin_map();
      if (!r.ok()) return {};
      std::string result;
      for (uint32_t i = 0u; i < mark.count && r.ok(); ++i) {
        const std::string_view k = r.read_map_key();
        if (k == "title") {
          result = std::string(r.read_str());
        } else {
          r.skip_value();
        }
      }
      r.end(mark);
      return result;
    }

    WinNativeViewHandle create(void* parent, std::span<const uint8_t> props, nv::native_component::Emit emit_fn) override {
      last_title = decode_title(props);
      emit = std::move(emit_fn);
      created = ::CreateWindowExW(0, L"STATIC", L"card", WS_CHILD | WS_VISIBLE, 0, 0, 10, 10,
                                  static_cast<HWND>(parent), nullptr, ::GetModuleHandleW(nullptr), nullptr);
      return {created};
    }
    void update(WinNativeViewHandle, std::span<const uint8_t> props) override {
      ++updates;
      last_title = decode_title(props);
    }
    void release(WinNativeViewHandle) noexcept override { ++releases; }
  };

  auto factory = std::make_shared<TestFactory>();
  nv::native_component_windows::registry().add("WinTestCard", factory);

  constexpr uint32_t kKnown = 2u, kUnknown = 3u, kProps1 = 10u, kProps2 = 11u;
  auto make_props = [](std::string_view title) {
    h::BinWriter bw;
    const auto mark = bw.begin_map(1u);
    bw.write_map_key("title");
    bw.write_str(title);
    bw.end(mark);
    return nv::native_component::encode_props_words(bw.bytes());
  };

  ScriptedApp app;
  app.w.create(1u);
  app.w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);
  app.w.create(kKnown);
  sized(app.w, kKnown, 120.0f, 40.0f);
  (void)app.w.set_str(kKnown, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT, "WinTestCard");
  app.w.define_resource(kProps1, nv::native_component::kPropsKind, make_props("hello"));
  app.w.set(kKnown, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, kProps1);

  app.w.create(kUnknown);
  sized(app.w, kUnknown, 140.0f, 30.0f);
  (void)app.w.set_str(kUnknown, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_COMPONENT, "WinUnknownWidget");

  const uint32_t kids[] = {kKnown, kUnknown};
  app.w.set_children(1u, kids);

  NvWinHostWindow window(WinHostWindowOptions{.title = "native-comp", .width = 320, .height = 200, .quit_on_destroy = false});
  std::string error;
  NV_CHECK(window.create(::GetModuleHandleW(nullptr), &error));
  nv::host_modules::register_component_plugins(window.host());
  NV_CHECK(window.host().attach_interface(&ScriptedApp::get_interface));
  pump_messages();

  NV_CHECK(factory->created != nullptr && ::IsWindow(factory->created));
  NV_CHECK(::GetParent(factory->created) == window.hwnd());
  NV_CHECK(factory->last_title == "hello");

  // `WinNativeChildHook` placed the child HWND at the node's laid-out DIP rect × scale.
  const float scale = window.host().config().scale_factor;
  RECT wr{};
  NV_CHECK(::GetWindowRect(factory->created, &wr));
  ::MapWindowPoints(nullptr, window.hwnd(), reinterpret_cast<LPPOINT>(&wr), 2);
  NV_CHECK(std::abs((wr.right - wr.left) - static_cast<int>(std::lround(120.0f * scale))) <= 2);
  NV_CHECK(std::abs((wr.bottom - wr.top) - static_cast<int>(std::lround(40.0f * scale))) <= 2);

  // Unregistered component mounted a `STATIC` placeholder child window with the canonical label.
  HWND placeholder = nullptr;
  for (HWND child = ::GetWindow(window.hwnd(), GW_CHILD); child != nullptr; child = ::GetWindow(child, GW_HWNDNEXT)) {
    if (child == factory->created) continue;
    wchar_t buf[128]{};
    ::GetWindowTextW(child, buf, 128);
    if (std::wstring_view(buf) == L"Unregistered native component: WinUnknownWidget") {
      placeholder = child;
      break;
    }
  }
  NV_CHECK(placeholder != nullptr && ::IsWindow(placeholder));

  // Props update flows to `Factory::update`, and `Emit` dispatches a custom event into the app.
  app.w.define_resource(kProps2, nv::native_component::kPropsKind, make_props("updated"));
  app.w.set(kKnown, NV_TABLE_NATIVE_COMPONENT_DESC, NV_TABLE_NATIVE_COMPONENT_PROPS, kProps2);
  flush(window.host());
  pump_messages();
  NV_CHECK(factory->updates >= 1 && factory->last_title == "updated");

  const uint8_t payload[] = {1u, 2u, 3u};
  NV_CHECK(static_cast<bool>(factory->emit));
  (void)factory->emit("onPress", payload);
  NV_CHECK(!app.events.empty() && app.events.back().ev.node == kKnown && app.events.back().custom_name() == "onPress");

  // Unmounting destroys both the registered child HWND and the `STATIC` placeholder HWND.
  const HWND known_hwnd = factory->created;
  app.w.set_children(1u, std::span<const uint32_t>());
  app.w.remove(kKnown);
  app.w.remove(kUnknown);
  flush(window.host());
  pump_messages();
  NV_CHECK(factory->releases == 1);
  NV_CHECK(!::IsWindow(known_hwnd) && !::IsWindow(placeholder));

  window.close();
  pump_messages();
}
#endif

/// Live Win32 HWND interactive scrollbar QA:
/// 1) Drag a scrollbar thumb via real `WM_LBUTTONDOWN` / `WM_MOUSEMOVE` / `WM_LBUTTONUP` + D2D
///    rendered pixel verification of the moved thumb;
/// 2) Click the scrollbar track (below and above the thumb) and confirm page jump + D2D pixels;
/// 3) Drag thumb, move outside the client rect, release outside (`WM_LBUTTONUP` while captured),
///    and confirm `::GetCapture() == nullptr` and subsequent moves do not scroll;
/// 4) Focus switch / Alt+Tab capture loss (`WM_CANCELMODE` + second window stealing capture ->
///    `WM_CAPTURECHANGED`) mid-drag ends the drag cleanly and allows a follow-up drag.
void test_live_window_scrollbar_drag_track_outside_release_and_capture_loss() {
  constexpr uint32_t kScroll = 2u, kTall = 3u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.create(kScroll);
  w.attach(kScroll, NV_TABLE_SCROLL_DESC);
  sized(w, kScroll, 200.0f, 100.0f);
  w.set(kScroll, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.set(kScroll, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_SCROLL);
  w.create(kTall);
  sized(w, kTall, 200.0f, 400.0f);
  w.set(kTall, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  const uint32_t tall[] = {kTall};
  w.set_children(kScroll, tall);
  const uint32_t top[] = {kScroll};
  w.set_children(1u, top);

  NvWinHostWindow window(
      WinHostWindowOptions{.title = "scrollbar-qa", .width = 240, .height = 160, .quit_on_destroy = false});
  std::string error;
  NV_CHECK(window.create(::GetModuleHandleW(nullptr), &error));
  NV_CHECK(window.host().attach_interface(&ScriptedApp::get_interface));
  ::ShowWindow(window.hwnd(), SW_SHOWNOACTIVATE);
  pump_messages();

  const float scale = window.host().config().scale_factor;
  const auto lparam_dip = [scale](float x, float y) -> LPARAM {
    const auto px = static_cast<int16_t>(std::lround(x * scale));
    const auto py = static_cast<int16_t>(std::lround(y * scale));
    return MAKELPARAM(static_cast<uint16_t>(px), static_cast<uint16_t>(py));
  };
  const auto scroll_y = [&window]() -> float { return node(window.host(), kScroll).scroll_y; };
  const auto is_thumb_pixel = [](uint32_t argb) -> bool {
    const int r = static_cast<int>((argb >> 16u) & 0xFFu);
    const int g = static_cast<int>((argb >> 8u) & 0xFFu);
    const int b = static_cast<int>(argb & 0xFFu);
    return b > r && r < 235 && g < 245;  // slate thumb blended over white
  };
  const auto render_offscreen = [&window](Offscreen& s) {
    NV_CHECK(SUCCEEDED(paint_visual_tree_d2d(s.rt, s.factory, window.host().visual_tree(),
                                             window.host().text_measurer(), s.cache)));
  };

  Offscreen off(240u, 160u);
  render_offscreen(off);
  NV_CHECK(is_thumb_pixel(off.pixel(194u, 15u)) && off.pixel(194u, 50u) == 0xFFFFFFFFu);

  // 1) Drag scrollbar thumb smoothly down halfway (travel 70.5 -> +35.25 DIPs => scroll_y ~150).
  ::SendMessageW(window.hwnd(), WM_LBUTTONDOWN, MK_LBUTTON, lparam_dip(194.0f, 15.0f));
  NV_CHECK(::GetCapture() == window.hwnd());
  ::SendMessageW(window.hwnd(), WM_MOUSEMOVE, MK_LBUTTON, lparam_dip(194.0f, 15.0f + 35.25f));
  NV_CHECK(approx(scroll_y(), 150.0, 1.5));
  render_offscreen(off);
  NV_CHECK(is_thumb_pixel(off.pixel(194u, 50u)) && off.pixel(194u, 15u) == 0xFFFFFFFFu);
  ::SendMessageW(window.hwnd(), WM_LBUTTONUP, 0, lparam_dip(194.0f, 50.25f));
  NV_CHECK(::GetCapture() == nullptr);

  // 2) Click scrollbar track below the thumb, then above the thumb (page jump + visual update).
  ::SendMessageW(window.hwnd(), WM_LBUTTONDOWN, MK_LBUTTON, lparam_dip(194.0f, 88.0f));
  ::SendMessageW(window.hwnd(), WM_LBUTTONUP, 0, lparam_dip(194.0f, 88.0f));
  NV_CHECK(::GetCapture() == nullptr && scroll_y() > 200.0f);
  const float after_track_down = scroll_y();
  render_offscreen(off);
  const auto thumb_after_down =
      window.host().visual_tree().scrollbar_thumbs(node(window.host(), kScroll), abs_rect(window.host(), kScroll));
  NV_CHECK(thumb_after_down.has_vertical());
  NV_CHECK(is_thumb_pixel(
      off.pixel(194u, static_cast<UINT>(std::lround(thumb_after_down.vertical.y + thumb_after_down.vertical.height * 0.5f)))));

  ::SendMessageW(window.hwnd(), WM_LBUTTONDOWN, MK_LBUTTON, lparam_dip(194.0f, 10.0f));
  ::SendMessageW(window.hwnd(), WM_LBUTTONUP, 0, lparam_dip(194.0f, 10.0f));
  NV_CHECK(::GetCapture() == nullptr && scroll_y() < after_track_down - 40.0f);

  // 3) Drag thumb, move cursor outside the window client rect, and release outside.
  NV_CHECK(window.host().dispatch_scroll(kScroll, 0.0f, -scroll_y()));
  NV_CHECK(approx(scroll_y(), 0.0, 0.5));
  ::SendMessageW(window.hwnd(), WM_LBUTTONDOWN, MK_LBUTTON, lparam_dip(194.0f, 15.0f));
  NV_CHECK(::GetCapture() == window.hwnd());
  ::SendMessageW(window.hwnd(), WM_MOUSEMOVE, MK_LBUTTON, lparam_dip(-40.0f, 220.0f));
  NV_CHECK(approx(scroll_y(), 300.0, 1.0));
  ::SendMessageW(window.hwnd(), WM_LBUTTONUP, 0, lparam_dip(-40.0f, 220.0f));
  NV_CHECK(::GetCapture() == nullptr);
  ::SendMessageW(window.hwnd(), WM_MOUSEMOVE, 0, lparam_dip(194.0f, 10.0f));
  NV_CHECK(approx(scroll_y(), 300.0, 1.0));  // release outside ended the drag cleanly

  // 4a) Alt+Tab / focus-switch capture loss via `WM_CANCELMODE` mid-drag.
  ::SendMessageW(window.hwnd(), WM_LBUTTONDOWN, MK_LBUTTON, lparam_dip(194.0f, 85.0f));
  NV_CHECK(::GetCapture() == window.hwnd());
  ::SendMessageW(window.hwnd(), WM_MOUSEMOVE, MK_LBUTTON, lparam_dip(194.0f, 50.0f));
  const float mid_cancel = scroll_y();
  NV_CHECK(mid_cancel > 50.0f && mid_cancel < 250.0f);
  ::SendMessageW(window.hwnd(), WM_CANCELMODE, 0, 0);  // DefWindowProc releases capture -> WM_CAPTURECHANGED
  NV_CHECK(::GetCapture() == nullptr);
  ::SendMessageW(window.hwnd(), WM_MOUSEMOVE, MK_LBUTTON, lparam_dip(194.0f, 5.0f));
  NV_CHECK(approx(scroll_y(), mid_cancel, 0.5));  // drag terminated by capture loss

  // 4b) Second top-level window stealing capture mid-drag (`WM_CAPTURECHANGED` directly).
  NvWinHostWindow other(
      WinHostWindowOptions{.title = "scrollbar-steal", .width = 160, .height = 120, .surface_id = 55u, .quit_on_destroy = false});
  NV_CHECK(other.create(::GetModuleHandleW(nullptr), &error));
  ::ShowWindow(other.hwnd(), SW_SHOWNOACTIVATE);
  const auto thumb_mid =
      window.host().visual_tree().scrollbar_thumbs(node(window.host(), kScroll), abs_rect(window.host(), kScroll));
  const float mid_ty = thumb_mid.vertical.y + thumb_mid.vertical.height * 0.5f;
  ::SendMessageW(window.hwnd(), WM_LBUTTONDOWN, MK_LBUTTON, lparam_dip(194.0f, mid_ty));
  NV_CHECK(::GetCapture() == window.hwnd());
  ::SetCapture(other.hwnd());  // Windows delivers WM_CAPTURECHANGED to `window.hwnd()`
  NV_CHECK(::GetCapture() == other.hwnd());
  ::ReleaseCapture();
  ::SendMessageW(window.hwnd(), WM_MOUSEMOVE, MK_LBUTTON, lparam_dip(194.0f, 5.0f));
  NV_CHECK(approx(scroll_y(), mid_cancel, 0.5));  // still terminated, no stuck drag

  // Follow-up drag after capture loss works normally.
  ::SendMessageW(window.hwnd(), WM_LBUTTONDOWN, MK_LBUTTON, lparam_dip(194.0f, mid_ty));
  NV_CHECK(::GetCapture() == window.hwnd());
  ::SendMessageW(window.hwnd(), WM_MOUSEMOVE, MK_LBUTTON, lparam_dip(194.0f, 5.0f));
  NV_CHECK(scroll_y() < mid_cancel - 50.0f);
  ::SendMessageW(window.hwnd(), WM_LBUTTONUP, 0, lparam_dip(194.0f, 5.0f));
  NV_CHECK(::GetCapture() == nullptr);

  other.close();
  window.close();
  pump_messages();
}

}  // namespace

void nv_test_win_window_hooks() {
  test_window_inputs_and_wakes();
  test_destroy_window_during_en_change_dispatch();
  test_window_uia_and_ime_messages();
  test_wm_dpichanged_syncs_once_at_the_new_scale();
  test_window_manager_windows();
  test_desktop_menu_hooks_and_translator();
  test_live_window_scrollbar_drag_track_outside_release_and_capture_loss();
#if NV_MOD_NATIVE_COMPONENT
  test_native_component_hwnd_lifecycle();
#endif
}

#include <nv/windows/d2d_internal.hpp>
#include <nv/windows/key_map.hpp>
#include <nv/windows/host_window_internal.hpp>

#include <nv/host/utf16.hpp>

#include <dwmapi.h>
#include <ole2.h>
#include <shellapi.h>
#include <windowsx.h>

#include <algorithm>
#include <cmath>
#include <cwchar>
#include <utility>

namespace nv::win {

namespace {

constexpr wchar_t kWindowClass[] = L"NvWinHostWindow";
constexpr DWORD kWindowStyle = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
constexpr float kWheelLineDips = 16.0f;  // one wheel "line" (x SPI_GETWHEELSCROLLLINES / CHARS)

UINT wheel_units(bool horizontal) noexcept {
  UINT units = 3u;
  (void)::SystemParametersInfoW(horizontal ? SPI_GETWHEELSCROLLCHARS : SPI_GETWHEELSCROLLLINES, 0, &units, 0);
  return units == WHEEL_PAGESCROLL ? 10u : units;
}

LONG px(float dips, float scale) noexcept { return static_cast<LONG>(std::lround(dips * scale)); }

DWORD ole_drop_effect(uint8_t effect) noexcept {
  switch (effect) {
    case NV_DROP_EFFECT_COPY: return DROPEFFECT_COPY;
    case NV_DROP_EFFECT_MOVE: return DROPEFFECT_MOVE;
    case NV_DROP_EFFECT_LINK: return DROPEFFECT_LINK;
    default: return DROPEFFECT_NONE;
  }
}

DWORD clamp_ole_effect(uint8_t wanted_nv, DWORD allowed) noexcept {
  if (wanted_nv == NV_DROP_EFFECT_NONE || allowed == DROPEFFECT_NONE) return DROPEFFECT_NONE;
  const DWORD pref = ole_drop_effect(wanted_nv);
  if ((allowed & pref) != 0u) return pref;
  if ((allowed & DROPEFFECT_COPY) != 0u) return DROPEFFECT_COPY;
  if ((allowed & DROPEFFECT_MOVE) != 0u) return DROPEFFECT_MOVE;
  if ((allowed & DROPEFFECT_LINK) != 0u) return DROPEFFECT_LINK;
  return DROPEFFECT_NONE;
}

void extract_data_object(IDataObject* data, std::vector<std::string>& files, std::string& text) {
  files.clear();
  text.clear();
  if (data == nullptr) return;
  FORMATETC fmt_drop{CF_HDROP, nullptr, DVASPECT_CONTENT, -1, TYMED_HGLOBAL};
  STGMEDIUM med{};
  if (SUCCEEDED(data->GetData(&fmt_drop, &med))) {
    if (med.tymed == TYMED_HGLOBAL && med.hGlobal != nullptr) {
      if (auto* hdrop = static_cast<HDROP>(::GlobalLock(med.hGlobal))) {
        const UINT count = ::DragQueryFileW(hdrop, 0xFFFFFFFFu, nullptr, 0u);
        for (UINT i = 0u; i < count && i < NV_DRAG_MAX_FILES; ++i) {
          const UINT len = ::DragQueryFileW(hdrop, i, nullptr, 0u);
          if (len == 0u) continue;
          std::wstring buf(len + 1u, L'\0');
          if (::DragQueryFileW(hdrop, i, buf.data(), len + 1u) > 0u) {
            buf.resize(len);
            files.push_back(host::wstring_to_utf8_or_empty(buf));
          }
        }
        ::GlobalUnlock(med.hGlobal);
      }
    }
    ::ReleaseStgMedium(&med);
  }
  FORMATETC fmt_text{CF_UNICODETEXT, nullptr, DVASPECT_CONTENT, -1, TYMED_HGLOBAL};
  STGMEDIUM med_text{};
  if (SUCCEEDED(data->GetData(&fmt_text, &med_text))) {
    if (med_text.tymed == TYMED_HGLOBAL && med_text.hGlobal != nullptr) {
      const SIZE_T byte_size = ::GlobalSize(med_text.hGlobal);
      const size_t max_wchars = static_cast<size_t>(byte_size) / sizeof(wchar_t);
      if (max_wchars > 0u) {
        if (const auto* wptr = static_cast<const wchar_t*>(::GlobalLock(med_text.hGlobal))) {
          const size_t wlen = ::wcsnlen(wptr, max_wchars);
          text = host::wstring_to_utf8_or_empty(std::wstring_view(wptr, wlen));
          ::GlobalUnlock(med_text.hGlobal);
        }
      }
    }
    ::ReleaseStgMedium(&med_text);
  }
}

class NvWinDropTarget final : public IDropTarget {
 public:
  NvWinDropTarget(HWND hwnd, NvWinHost* host) noexcept : hwnd_(hwnd), host_(host) {}
  void detach() noexcept {
    hwnd_ = nullptr;
    host_ = nullptr;
  }
  HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** ppv) override {
    if (ppv == nullptr) return E_POINTER;
    if (riid == IID_IUnknown || riid == IID_IDropTarget) {
      *ppv = static_cast<IDropTarget*>(this);
      AddRef();
      return S_OK;
    }
    *ppv = nullptr;
    return E_NOINTERFACE;
  }
  ULONG STDMETHODCALLTYPE AddRef() override { return static_cast<ULONG>(ref_.fetch_add(1u, std::memory_order_relaxed) + 1u); }
  ULONG STDMETHODCALLTYPE Release() override {
    const ULONG next = static_cast<ULONG>(ref_.fetch_sub(1u, std::memory_order_acq_rel) - 1u);
    if (next == 0u) delete this;
    return next;
  }
  HRESULT STDMETHODCALLTYPE DragEnter(IDataObject* data, DWORD, POINTL pt, DWORD* effect) override {
    if (host_ == nullptr || hwnd_ == nullptr || effect == nullptr) return E_UNEXPECTED;
    const DWORD allowed = *effect;
    std::vector<std::string> files;
    std::string text;
    extract_data_object(data, files, text);
    const auto [x, y] = to_dips(pt);
    *effect = clamp_ole_effect(host_->external_drag_enter(x, y, files, text), allowed);
    return S_OK;
  }
  HRESULT STDMETHODCALLTYPE DragOver(DWORD, POINTL pt, DWORD* effect) override {
    if (host_ == nullptr || hwnd_ == nullptr || effect == nullptr) return E_UNEXPECTED;
    const DWORD allowed = *effect;
    const auto [x, y] = to_dips(pt);
    *effect = clamp_ole_effect(host_->external_drag_over(x, y), allowed);
    return S_OK;
  }
  HRESULT STDMETHODCALLTYPE DragLeave() override {
    if (host_ != nullptr) host_->external_drag_leave();
    return S_OK;
  }
  HRESULT STDMETHODCALLTYPE Drop(IDataObject* data, DWORD, POINTL pt, DWORD* effect) override {
    if (host_ == nullptr || hwnd_ == nullptr || effect == nullptr) return E_UNEXPECTED;
    const DWORD allowed = *effect;
    std::vector<std::string> files;
    std::string text;
    extract_data_object(data, files, text);
    const auto [x, y] = to_dips(pt);
    *effect = clamp_ole_effect(host_->external_drop(x, y, files, text), allowed);
    return S_OK;
  }

 private:
  std::pair<float, float> to_dips(POINTL pt) const noexcept {
    POINT client{pt.x, pt.y};
    ::ScreenToClient(hwnd_, &client);
    const UINT dpi = ::GetDpiForWindow(hwnd_);
    const float scale = dpi > 0u ? static_cast<float>(dpi) / 96.0f : 1.0f;
    return {static_cast<float>(client.x) / scale, static_cast<float>(client.y) / scale};
  }
  std::atomic<uint32_t> ref_{1u};
  HWND hwnd_ = nullptr;
  NvWinHost* host_ = nullptr;
};

}  // namespace

using host_window_internal::ScopedFlag;

LPCWSTR system_cursor(uint8_t kind) noexcept {
  switch (kind) {
    case NV_CURSOR_KIND_POINTER: return IDC_HAND;
    case NV_CURSOR_KIND_TEXT: return IDC_IBEAM;
    case NV_CURSOR_KIND_GRAB:
    case NV_CURSOR_KIND_GRABBING:
    case NV_CURSOR_KIND_MOVE: return IDC_SIZEALL;
    case NV_CURSOR_KIND_NOT_ALLOWED: return IDC_NO;
    case NV_CURSOR_KIND_COL_RESIZE: return IDC_SIZEWE;
    case NV_CURSOR_KIND_ROW_RESIZE: return IDC_SIZENS;
    case NV_CURSOR_KIND_CROSSHAIR: return IDC_CROSS;
    case NV_CURSOR_KIND_PROGRESS: return IDC_APPSTARTING;
    case NV_CURSOR_KIND_WAIT: return IDC_WAIT;
    case NV_CURSOR_KIND_COPY: return IDC_ARROW;
    case NV_CURSOR_KIND_ALIAS: return IDC_HAND;
    default: return IDC_ARROW;  // auto / default
  }
}

NvWinHostWindow::NvWinHostWindow(WinHostWindowOptions options, WinWindowHooks hooks)
    : options_(std::move(options)), hooks_(std::move(hooks)) {}

NvWinHostWindow::~NvWinHostWindow() {
  alive_->store(false, std::memory_order_release);
  on_destroy_ = {};
  message_hook_ = {};
  on_hwnd_ready_ = {};
  wake_hwnd_.store(nullptr, std::memory_order_release);
  if (host_ != nullptr) {
    host_->set_wake_poster({});  // drains in-flight wakes
    host_->set_on_change({});
    host_->set_on_scene_sync({});
    host_->set_on_post_sync({});
  }
  { std::lock_guard<std::mutex> lock(keyboard_delivery_->mu); keyboard_delivery_->revoked = true; keyboard_delivery_->wake_hwnd = nullptr; }
  revoke_drop_target();
  input_pane_guard_.reset();
  destroy_a11y();
  if (auto teardown = std::exchange(on_hwnd_teardown_, {}); teardown) {
    teardown(options_.surface_id);
  }
  if (host_ != nullptr) host_->visual_tree().detach_native_children();
  if (live_paint_interval_ms_ && hwnd_ != nullptr && ::IsWindow(hwnd_)) ::KillTimer(hwnd_, kLivePaintTimerId);
  live_paint_interval_ms_ = 0u;
  kill_tick_timer();
  kill_scroll_snap_timer();
  kill_wheel_pinch_timer();
  discard_render_target();
  if (hwnd_ != nullptr && ::IsWindow(hwnd_)) ::DestroyWindow(hwnd_);
  if (d2d_factory_ != nullptr) d2d_factory_->Release();
  if (ole_initialized_) {
    ::OleUninitialize();
    ole_initialized_ = false;
  }
}

void NvWinHostWindow::revoke_drop_target() noexcept {
  if (drop_target_ == nullptr) return;
  static_cast<NvWinDropTarget*>(drop_target_)->detach();
  if (hwnd_ != nullptr && ::IsWindow(hwnd_)) (void)::RevokeDragDrop(hwnd_);
  drop_target_->Release();
  drop_target_ = nullptr;
}

RECT NvWinHostWindow::outer_rect(int width_dips, int height_dips) const noexcept {
  const UINT dpi = hwnd_ != nullptr ? ::GetDpiForWindow(hwnd_) : ::GetDpiForSystem();
  RECT r{0, 0, ::MulDiv(std::max(1, width_dips), static_cast<int>(dpi), 96), ::MulDiv(std::max(1, height_dips), static_cast<int>(dpi), 96)};
  const DWORD style = options_.borderless_flyout ? (WS_POPUP | WS_CLIPCHILDREN) : kWindowStyle;
  DWORD ex_style = 0u;
  if (options_.borderless_flyout || options_.tool_window) ex_style |= WS_EX_TOOLWINDOW;
  if (options_.always_on_top || options_.borderless_flyout) ex_style |= WS_EX_TOPMOST;
  ::AdjustWindowRectExForDpi(&r, style, FALSE, ex_style, dpi);
  return r;
}

bool NvWinHostWindow::create(HINSTANCE instance, std::string* error) {
  const auto fail = [error](const char* why) {
    if (error != nullptr && error->empty()) *error = why;
    return false;
  };
  if (host_ == nullptr) {
    host_ = NvWinHost::create(WinHostConfig{.surface_id = options_.surface_id, .width = static_cast<float>(std::max(1, options_.width)),
                                             .height = static_cast<float>(std::max(1, options_.height))},
                               error);
    if (host_ == nullptr) return fail("creating the runtime surface failed");
  }
  if (d2d_factory_ == nullptr && FAILED(::D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, &d2d_factory_))) {
    d2d_factory_ = nullptr;
    return fail("D2D1CreateFactory failed");
  }
  WNDCLASSEXW wc{};
  wc.cbSize = sizeof(wc);
  wc.style = CS_HREDRAW | CS_VREDRAW;
  wc.lpfnWndProc = &NvWinHostWindow::static_wnd_proc;
  wc.hInstance = instance;
  wc.hCursor = ::LoadCursorW(nullptr, IDC_ARROW);
  wc.lpszClassName = kWindowClass;
  (void)::RegisterClassExW(&wc);  // a second window reuses the class

  const RECT frame = outer_rect(options_.width, options_.height);
  const std::wstring title = host::utf8_to_wstring_lossy(options_.title);
  const DWORD style = options_.borderless_flyout ? (WS_POPUP | WS_CLIPCHILDREN) : kWindowStyle;
  DWORD ex_style = 0u;
  if (options_.borderless_flyout || options_.tool_window) ex_style |= WS_EX_TOOLWINDOW;
  if (options_.always_on_top || options_.borderless_flyout) ex_style |= WS_EX_TOPMOST;
  hwnd_ = ::CreateWindowExW(ex_style, kWindowClass, title.c_str(), style, CW_USEDEFAULT, CW_USEDEFAULT,
                            frame.right - frame.left, frame.bottom - frame.top, nullptr, nullptr, instance, this);
  if (hwnd_ == nullptr) {
    wake_hwnd_.store(nullptr, std::memory_order_release);  // WM_NCCREATE may have published it
    return fail("CreateWindowExW failed");
  }
  if (hooks_.apply_window_style) {
    hooks_.apply_window_style(hwnd_, options_);
  }
  // The core gesture arena owns touch long press: no OS press-and-hold right click / feedback.
  (void)::SetPropW(hwnd_, L"MicrosoftTabletPenServiceProperty",
                   reinterpret_cast<HANDLE>(static_cast<uintptr_t>(0x00000001u /* TABLET_DISABLE_PRESSANDHOLD */)));
  report_gesture_settings();
  if (on_hwnd_ready_) {
    on_hwnd_ready_(options_.surface_id, hwnd_);
  }
  // Initialize injected UIA provider before `show()` (never inside `WM_GETOBJECT`).
  if (hooks_.create_a11y_provider) {
    a11y_ = hooks_.create_a11y_provider(hwnd_, ::GetFocus() == hwnd_,
                                        [this](WinA11yAction act) { enqueue_a11y_action(std::move(act)); });
  }
  if (hooks_.attach_input_pane) {
    { std::lock_guard<std::mutex> lock(keyboard_delivery_->mu); keyboard_delivery_->revoked = false; keyboard_delivery_->wake_hwnd = hwnd_; }
    input_pane_guard_ = hooks_.attach_input_pane(hwnd_, [delivery = keyboard_delivery_](WinKeyboardInsetEvent ev) {
      HWND target = nullptr;
      { std::lock_guard<std::mutex> lock(delivery->mu); if (delivery->revoked) return; delivery->pending = ev; delivery->has_pending = true; target = delivery->wake_hwnd; }
      if (target != nullptr) (void)::PostMessageW(target, WM_APP_KEYBOARD_INSETS, 0, 0);
    });
  }
  // Wakes fire on any thread, also inline inside attach / restore_state: always queue them.
  host_->set_wake_poster([this] {
    if (HWND target = wake_hwnd_.load(std::memory_order_acquire); target != nullptr) {
      (void)::PostMessageW(target, WM_APP_WAKE, 0, 0);
    }
  });
  host_->set_on_change([this] { on_change(); });
  host_->set_on_scene_sync([this](const host::RuntimeSceneGuard& g) { sync_a11y_with_guard(g); });
  host_->set_on_post_sync([this] {
    sync_tick_timer();
    if (host_->pending_scroll_snap_node() == 0u) kill_scroll_snap_timer();
  });
  host_->visual_tree().set_native_context(WinNativeSyncContext{
      hwnd_, host_.get(), effective_dpi_scale(), &NvWinHostWindow::on_native_tab, &NvWinHostWindow::on_native_focus, this});
  const HRESULT ole_hr = ::OleInitialize(nullptr);
  if (ole_hr == S_OK || ole_hr == S_FALSE) {
    ole_initialized_ = true;
    auto* target = new NvWinDropTarget(hwnd_, host_.get());
    if (SUCCEEDED(::RegisterDragDrop(hwnd_, target))) {
      drop_target_ = target;
    } else {
      target->detach();
      target->Release();
    }
  }
  sync_surface_size();
  return true;
}

void NvWinHostWindow::show(int cmd_show) {
  if (hwnd_ == nullptr) return;
  ::ShowWindow(hwnd_, cmd_show);
  ::UpdateWindow(hwnd_);
  if (host_ != nullptr) (void)host_->sync_window_display_corners(hwnd_);
  sync_tick_timer();
  sync_live_paint_timer();
}

int NvWinHostWindow::run_message_loop(WinMessageTranslator translator) {
  MSG msg{};
  while (::GetMessageW(&msg, nullptr, 0, 0) > 0) {
    if (translator && translator(msg)) continue;
    ::TranslateMessage(&msg);
    ::DispatchMessageW(&msg);
  }
  return static_cast<int>(msg.wParam);
}

float NvWinHostWindow::dpi_scale() const noexcept {
  const UINT dpi = hwnd_ != nullptr ? ::GetDpiForWindow(hwnd_) : 0u;
  return dpi > 0u ? static_cast<float>(dpi) / 96.0f : 1.0f;
}

float NvWinHostWindow::effective_dpi_scale() const noexcept {
  return (std::isfinite(active_scale_) && active_scale_ > 0.0f) ? active_scale_ : dpi_scale();
}

bool NvWinHostWindow::save_screenshot_bmp(std::string_view out_bmp_path, std::string* out_error) {
  const WinHostConfig& c = host_->config();
  const auto size = [&c](float dips) { return static_cast<uint32_t>(std::max(1.0f, std::round(dips * c.scale_factor))); };
  return render_visual_tree_to_bmp(host_->visual_tree(), host_->text_measurer(), size(c.width), size(c.height),
                                   c.scale_factor, out_bmp_path, out_error);
}

void NvWinHostWindow::set_title(std::string_view title) {
  options_.title.assign(title);
  if (hwnd_ != nullptr) ::SetWindowTextW(hwnd_, host::utf8_to_wstring_lossy(options_.title).c_str());
}

void NvWinHostWindow::set_bounds(int x, int y, int width, int height) {
  if (hwnd_ == nullptr || width <= 0 || height <= 0) return;
  uint32_t target_dpi = 96u;
  int32_t phys_x = 0;
  int32_t phys_y = 0;
  int32_t phys_w = 0;
  int32_t phys_h = 0;
  if (hooks_.logical_rect_to_physical) {
    hooks_.logical_rect_to_physical(
        static_cast<float>(x), static_cast<float>(y),
        static_cast<float>(width), static_cast<float>(height),
        &phys_x, &phys_y, &phys_w, &phys_h, &target_dpi);
  } else {
    target_dpi = ::GetDpiForWindow(hwnd_);
    if (target_dpi == 0u) target_dpi = 96u;
    phys_x = ::MulDiv(x, static_cast<int>(target_dpi), 96);
    phys_y = ::MulDiv(y, static_cast<int>(target_dpi), 96);
    phys_w = ::MulDiv(width, static_cast<int>(target_dpi), 96);
    phys_h = ::MulDiv(height, static_cast<int>(target_dpi), 96);
  }
  if (target_dpi == 0u) target_dpi = 96u;
  RECT outer{0, 0, phys_w, phys_h};
  const DWORD style = options_.borderless_flyout ? (WS_POPUP | WS_CLIPCHILDREN) : kWindowStyle;
  DWORD ex_style = 0u;
  if (options_.borderless_flyout || options_.tool_window) ex_style |= WS_EX_TOOLWINDOW;
  if (options_.always_on_top || options_.borderless_flyout) ex_style |= WS_EX_TOPMOST;
  ::AdjustWindowRectExForDpi(&outer, style, FALSE, ex_style, static_cast<UINT>(target_dpi));
  ::SetWindowPos(hwnd_, nullptr, phys_x, phys_y, outer.right - outer.left, outer.bottom - outer.top,
                 SWP_NOZORDER | SWP_NOACTIVATE);
}

void NvWinHostWindow::focus() {
  if (hwnd_ == nullptr) return;
  ::SetForegroundWindow(hwnd_);
  ::SetFocus(hwnd_);
}

void NvWinHostWindow::close() {
  if (hwnd_ != nullptr && ::IsWindow(hwnd_)) ::DestroyWindow(hwnd_);
}

void NvWinHostWindow::notify_memory_pressure(NvMemoryPressureLevel level) noexcept {
  if (host_ != nullptr) host_->notify_memory_pressure(level);
  if (level >= NV_MEMORY_PRESSURE_BACKGROUND) cache_.release();
}

void NvWinHostWindow::hibernate() noexcept {
  if (live_paint_interval_ms_ && hwnd_ != nullptr && ::IsWindow(hwnd_)) ::KillTimer(hwnd_, kLivePaintTimerId);
  live_paint_interval_ms_ = 0u;
  kill_tick_timer();
  kill_scroll_snap_timer();
  kill_wheel_pinch_timer();
  (void)host_->end_wheel_pinch(true);
  if (hwnd_ != nullptr && ::IsWindow(hwnd_)) ::ShowWindow(hwnd_, SW_HIDE);
  notify_memory_pressure(NV_MEMORY_PRESSURE_BACKGROUND);
  discard_render_target();
}

void NvWinHostWindow::kill_tick_timer() noexcept {
  if (tick_timer_active_ && hwnd_ != nullptr && ::IsWindow(hwnd_)) {
    ::KillTimer(hwnd_, kTickTimerId);
  }
  tick_timer_active_ = false;
}

void NvWinHostWindow::kill_wheel_pinch_timer() noexcept {
  if (wheel_pinch_timer_active_ && hwnd_ != nullptr && ::IsWindow(hwnd_)) ::KillTimer(hwnd_, kWheelPinchTimerId);
  wheel_pinch_timer_active_ = false;
}

void NvWinHostWindow::kill_scroll_snap_timer() noexcept {
  if (scroll_snap_timer_active_ && hwnd_ != nullptr && ::IsWindow(hwnd_)) {
    ::KillTimer(hwnd_, kScrollSnapTimerId);
  }
  scroll_snap_timer_active_ = false;
}

void NvWinHostWindow::sync_tick_timer() noexcept {
  if (hwnd_ == nullptr || !::IsWindow(hwnd_) || host_ == nullptr) {
    kill_tick_timer();
    return;
  }
  const NvTickOutcome& out = host_->session().last_tick_outcome();
  UINT delay_ms = 0u;
  if (out.demand == NV_TICK_DEMAND_NEXT_FRAME) {
    delay_ms = 16u;
    DWM_TIMING_INFO info{};
    info.cbSize = sizeof(info);
    if (SUCCEEDED(::DwmGetCompositionTimingInfo(nullptr, &info)) &&
        info.rateRefresh.uiNumerator > 0u && info.rateRefresh.uiDenominator > 0u) {
      const uint64_t ms = (static_cast<uint64_t>(info.rateRefresh.uiDenominator) * 1000u) /
                          static_cast<uint64_t>(info.rateRefresh.uiNumerator);
      if (ms >= 1u && ms <= 1000u) delay_ms = static_cast<UINT>(ms);
    }
  } else if (out.demand == NV_TICK_DEMAND_AFTER_MS) {
    delay_ms = std::clamp<UINT>(static_cast<UINT>(out.next_tick_ms), 1u, USER_TIMER_MAXIMUM);
  } else {
    kill_tick_timer();
    return;
  }
  tick_timer_active_ = ::SetTimer(hwnd_, kTickTimerId, delay_ms, nullptr) != 0u;
}

void NvWinHostWindow::sync_live_paint_timer() noexcept {
  const UINT interval = hwnd_ && host_ ? host_->visual_tree().components().live_paint_interval_ms() : 0u;
  if (interval == live_paint_interval_ms_) return;
  if (live_paint_interval_ms_ && hwnd_ && ::IsWindow(hwnd_)) ::KillTimer(hwnd_, kLivePaintTimerId);
  live_paint_interval_ms_ = interval && ::SetTimer(hwnd_, kLivePaintTimerId, interval, nullptr) ? interval : 0u;
}

void NvWinHostWindow::on_change() {
  if (hwnd_ == nullptr) return;
  const Rect damage = host_->take_damage();  // only what changed (hover without app changes: nothing)
  if (!damage.empty()) {
    const float s = effective_dpi_scale();
    const RECT r{px(damage.x, s) - 1, px(damage.y, s) - 1, px(damage.right(), s) + 1, px(damage.bottom(), s) + 1};
    ::InvalidateRect(hwnd_, &r, FALSE);
  }
  sync_live_paint_timer();
  schedule_native_sync();
}

void NvWinHostWindow::schedule_native_sync() {
  if (hwnd_ == nullptr || native_sync_posted_ || syncing_native_inline_) return;
  native_sync_posted_ = ::PostMessageW(hwnd_, WM_APP_SYNC_NATIVE_VIEWS, 0, 0) != FALSE;
}

bool NvWinHostWindow::ensure_render_target() {
  if (render_target_ != nullptr) return true;
  if (hwnd_ == nullptr || d2d_factory_ == nullptr) return false;
  RECT rc{};
  ::GetClientRect(hwnd_, &rc);
  const D2D1_SIZE_U size = D2D1::SizeU(static_cast<UINT32>(std::max<LONG>(1, rc.right - rc.left)),
                                       static_cast<UINT32>(std::max<LONG>(1, rc.bottom - rc.top)));
  if (FAILED(d2d_factory_->CreateHwndRenderTarget(D2D1::RenderTargetProperties(),
                                                  D2D1::HwndRenderTargetProperties(hwnd_, size), &render_target_))) {
    render_target_ = nullptr;
    return false;
  }
  const float dpi = 96.0f * effective_dpi_scale();
  render_target_->SetDpi(dpi, dpi);
  return true;
}

void NvWinHostWindow::discard_render_target() noexcept {
  cache_.release();  // its bitmaps belong to the target
  if (host_ != nullptr) host_->prune_paint_resources();
  if (render_target_ == nullptr) return;
  render_target_->Release();
  render_target_ = nullptr;
}

void NvWinHostWindow::on_paint() {
  PAINTSTRUCT ps{};
  ::BeginPaint(hwnd_, &ps);
  const float s = effective_dpi_scale();
  const Rect dirty{static_cast<float>(ps.rcPaint.left) / s, static_cast<float>(ps.rcPaint.top) / s,
                   static_cast<float>(ps.rcPaint.right - ps.rcPaint.left) / s,
                   static_cast<float>(ps.rcPaint.bottom - ps.rcPaint.top) / s};
  if (!dirty.empty() && ensure_render_target() &&
      paint_visual_tree_d2d(render_target_, d2d_factory_, host_->visual_tree(), host_->text_measurer(), cache_, &dirty) ==
          D2DERR_RECREATE_TARGET) {
    discard_render_target();  // device lost: rebuild on the next paint
    ::InvalidateRect(hwnd_, nullptr, FALSE);
  }
  ::EndPaint(hwnd_, &ps);
}

void NvWinHostWindow::sync_surface_size(float scale_override) {
  RECT rc{};
  if (hwnd_ == nullptr || !::GetClientRect(hwnd_, &rc)) return;
  const LONG w = rc.right - rc.left, h = rc.bottom - rc.top;
  if (w <= 0 || h <= 0) return;  // minimized
  const bool has_override = std::isfinite(scale_override) && scale_override > 0.0f;
  const float raw_scale = has_override ? scale_override : dpi_scale();
  const float scale = (std::isfinite(raw_scale) && raw_scale > 0.0f) ? raw_scale : 1.0f;
  // Store active scale before notifying host/a11y/inputs so synchronous callbacks never read stale GetDpiForWindow.
  active_scale_ = scale;
  if (render_target_ != nullptr) {
    (void)render_target_->Resize(D2D1::SizeU(static_cast<UINT32>(w), static_cast<UINT32>(h)));
    const float dpi = 96.0f * scale;
    render_target_->SetDpi(dpi, dpi);
  }
  if (has_override) {
    const ScopedFlag inline_guard(syncing_native_inline_);
    host_->set_surface_size(static_cast<float>(w) / scale, static_cast<float>(h) / scale, scale);
    host_->visual_tree().sync_native_children(scale);  // rescale native child fonts & placement on WM_DPICHANGED
    sync_a11y_now();
  } else {
    host_->set_surface_size(static_cast<float>(w) / scale, static_cast<float>(h) / scale, scale);
    schedule_native_sync();  // native children follow the DPI scale
  }
  (void)host_->sync_window_display_corners(hwnd_);
  ::InvalidateRect(hwnd_, nullptr, FALSE);
}

void NvWinHostWindow::on_wheel(WPARAM wparam, LPARAM lparam, bool horizontal) {
  POINT pt{GET_X_LPARAM(lparam), GET_Y_LPARAM(lparam)};  // screen coordinates
  ::ScreenToClient(hwnd_, &pt);
  const bool shift_horizontal = !horizontal && ((GET_KEYSTATE_WPARAM(wparam) & MK_SHIFT) != 0);
  const float notches = static_cast<float>(GET_WHEEL_DELTA_WPARAM(wparam)) / static_cast<float>(WHEEL_DELTA);
  const uint64_t ts_us = static_cast<uint64_t>(static_cast<uint32_t>(::GetMessageTime())) * 1000ULL;
  if (!horizontal && (GET_KEYSTATE_WPARAM(wparam) & MK_CONTROL) != 0) {
    // Ctrl+wheel is a pinch (a Precision Touchpad pinch arrives this way), never a scroll.
    const auto alive = alive_;
    (void)host_->wheel_pinch(dip(pt.x), dip(pt.y), notches, win32_modifier_flags(0, false), ts_us);
    if (alive->load(std::memory_order_acquire) && hwnd_ != nullptr && ::IsWindow(hwnd_)) {
      wheel_pinch_timer_active_ = ::SetTimer(hwnd_, kWheelPinchTimerId, kWheelPinchIdleMs, nullptr) != 0u;
    }
    return;
  }
  if (wheel_pinch_timer_active_) {  // Ctrl released mid-burst: the pinch ends before the scroll
    const auto alive = alive_;
    kill_wheel_pinch_timer();
    (void)host_->end_wheel_pinch(false, ts_us);
    if (!alive->load(std::memory_order_acquire)) return;
  }
  const float step = notches * static_cast<float>(wheel_units(horizontal || shift_horizontal)) * kWheelLineDips;
  // Vertical wheel down (negative) scrolls down (+dy) or right (+dx) when Shift is held;
  // horizontal tilt right (positive WM_MOUSEHWHEEL) scrolls right (+dx).
  const float dx = horizontal ? step : (shift_horizontal ? -step : 0.0f);
  const float dy = (horizontal || shift_horizontal) ? 0.0f : -step;
  const auto alive = alive_;
  (void)host_->wheel_at(dip(pt.x), dip(pt.y), dx, dy, ts_us);
  if (alive->load(std::memory_order_acquire) && hwnd_ != nullptr && ::IsWindow(hwnd_) &&
      host_->pending_scroll_snap_node() != 0u) {
    scroll_snap_timer_active_ = ::SetTimer(hwnd_, kScrollSnapTimerId, 60u, nullptr) != 0u;
  }
}

void NvWinHostWindow::on_native_tab(void* user, bool reverse) {
  auto* self = static_cast<NvWinHostWindow*>(user);
  if (self == nullptr || self->host_ == nullptr) return;
  const auto alive = self->alive_;
  const uint32_t next = self->host_->step_tab_focus(reverse);
  if (!alive->load(std::memory_order_acquire)) return;
  self->sync_native_focus(next);
  if (!alive->load(std::memory_order_acquire)) return;
  self->sync_a11y_now();
}

bool NvWinHostWindow::on_native_focus(void* user, uint32_t node_id) {
  auto* self = static_cast<NvWinHostWindow*>(user);
  if (self == nullptr || self->host_ == nullptr) return false;
  if (self->host_->focused_node() == node_id) return true;
  const auto alive = self->alive_;
  if ((void)self->host_->set_focused_node(node_id); !alive->load(std::memory_order_acquire)) return false;
  return self->sync_native_focus(self->host_->focused_node()), alive->load(std::memory_order_acquire);
}

void NvWinHostWindow::sync_native_focus(uint32_t focused_node) {
  if (hwnd_ == nullptr) return;
  if (focused_node == 0u || !host_->visual_tree().focus_native_node(focused_node)) {
    ::SetFocus(hwnd_);
  }
}

void NvWinHostWindow::on_key(WPARAM wparam, LPARAM lparam, bool pressed) {
  const auto alive = alive_;
  const MappedWinKey mk = map_win32_key(wparam, lparam, pressed);
  const uint32_t prev_focus = host_->focused_node();
  const KeyResult r = host_->handle_key(pressed, mk.key, mk.code, mk.flags, mk.key_code);
  if (!alive->load(std::memory_order_acquire)) return;
  if (pressed && !r.default_prevented && (mk.flags & NV_EVENT_FLAG_MOD_CTRL) != 0u &&
      (mk.flags & (NV_EVENT_FLAG_MOD_ALT | NV_EVENT_FLAG_MOD_META)) == 0u && (mk.key == "v" || mk.key == "V")) {
    (void)handle_paste_clipboard(mk.flags);
    if (!alive->load(std::memory_order_acquire)) return;
  }
  if (pressed && !r.handled) {
    (void)handle_selection_key(mk.key, mk.flags);
  }
  if (r.focused_node != prev_focus) {
    sync_native_focus(r.focused_node);
    if (!alive->load(std::memory_order_acquire)) return;
    sync_a11y_now();
  }
}

}  // namespace nv::win

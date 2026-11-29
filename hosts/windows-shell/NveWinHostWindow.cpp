#include "NveWinD2DInternal.hpp"
#include "NveWinKeyMap.hpp"
#include "NveWinTextOffsets.hpp"

#include <nve_a11y_win.h>
#include <nve/host/urls.hpp>
#include <nve/host/utf16.hpp>

#include <ole2.h>
#include <shellapi.h>
#include <windowsx.h>

#include <algorithm>
#include <cmath>
#include <cwchar>
#include <utility>

extern "C" {

static int nve_win_scene_resource_lookup(void* ctx, uint32_t resource_id, uint64_t expected_kind,
                                         const uint8_t** out_ptr, size_t* out_len) {
  if (ctx == nullptr || out_ptr == nullptr || out_len == nullptr || resource_id == 0u) return 0;
  const auto* guard = static_cast<const nve::host::RuntimeSceneGuard*>(ctx);
  const auto res = guard->resource(resource_id);
  if (!res || res->kind.value != expected_kind) return 0;
  *out_ptr = res->bytes.data();
  *out_len = res->bytes.size();
  return 1;
}

static void nve_win_a11y_action_cb(void* ctx, const NveA11yWinAction* action) {
  if (ctx == nullptr || action == nullptr) return;
  static_cast<nve::win::NveWinHostWindow*>(ctx)->enqueue_a11y_action(*action);
}

}  // extern "C"

namespace nve::win {

namespace {

constexpr wchar_t kWindowClass[] = L"NveWinHostWindow";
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
    case NVE_DROP_EFFECT_COPY: return DROPEFFECT_COPY;
    case NVE_DROP_EFFECT_MOVE: return DROPEFFECT_MOVE;
    case NVE_DROP_EFFECT_LINK: return DROPEFFECT_LINK;
    default: return DROPEFFECT_NONE;
  }
}

DWORD clamp_ole_effect(uint8_t wanted_nve, DWORD allowed) noexcept {
  if (wanted_nve == NVE_DROP_EFFECT_NONE || allowed == DROPEFFECT_NONE) return DROPEFFECT_NONE;
  const DWORD pref = ole_drop_effect(wanted_nve);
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
        for (UINT i = 0u; i < count && i < NVE_DRAG_MAX_FILES; ++i) {
          const UINT len = ::DragQueryFileW(hdrop, i, nullptr, 0u);
          if (len == 0u) continue;
          std::wstring buf(len + 1u, L'\0');
          if (::DragQueryFileW(hdrop, i, buf.data(), len + 1u) > 0u) {
            buf.resize(len);
            files.push_back(narrow(buf));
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
          text = narrow(std::wstring_view(wptr, wlen));
          ::GlobalUnlock(med_text.hGlobal);
        }
      }
    }
    ::ReleaseStgMedium(&med_text);
  }
}

class NveWinDropTarget final : public IDropTarget {
 public:
  NveWinDropTarget(HWND hwnd, NveWinHost* host) noexcept : hwnd_(hwnd), host_(host) {}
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
  NveWinHost* host_ = nullptr;
};

/// RAII: sets a re-entrancy flag for one scope and restores its previous value on exit.
class ScopedFlag {
 public:
  explicit ScopedFlag(bool& flag) noexcept : flag_(flag), prev_(flag) { flag_ = true; }
  ~ScopedFlag() noexcept { flag_ = prev_; }
  ScopedFlag(const ScopedFlag&) = delete;
  ScopedFlag& operator=(const ScopedFlag&) = delete;

 private:
  bool& flag_;
  bool prev_;
};

}  // namespace

LPCWSTR system_cursor(uint8_t kind) noexcept {
  switch (kind) {
    case NVE_CURSOR_KIND_POINTER: return IDC_HAND;
    case NVE_CURSOR_KIND_TEXT: return IDC_IBEAM;
    case NVE_CURSOR_KIND_GRAB:
    case NVE_CURSOR_KIND_GRABBING:
    case NVE_CURSOR_KIND_MOVE: return IDC_SIZEALL;
    case NVE_CURSOR_KIND_NOT_ALLOWED: return IDC_NO;
    case NVE_CURSOR_KIND_COL_RESIZE: return IDC_SIZEWE;
    case NVE_CURSOR_KIND_ROW_RESIZE: return IDC_SIZENS;
    case NVE_CURSOR_KIND_CROSSHAIR: return IDC_CROSS;
    case NVE_CURSOR_KIND_PROGRESS: return IDC_APPSTARTING;
    case NVE_CURSOR_KIND_WAIT: return IDC_WAIT;
    case NVE_CURSOR_KIND_COPY: return IDC_ARROW;
    case NVE_CURSOR_KIND_ALIAS: return IDC_HAND;
    default: return IDC_ARROW;  // auto / default
  }
}

NveWinHostWindow::NveWinHostWindow(WinHostWindowOptions options) : options_(std::move(options)) {}

NveWinHostWindow::~NveWinHostWindow() {
  alive_->store(false, std::memory_order_release);
  on_destroy_ = {};
  wake_hwnd_.store(nullptr, std::memory_order_release);
  if (host_ != nullptr) {
    host_->set_wake_poster({});  // drains in-flight wakes
    host_->set_on_change({});
    host_->set_on_scene_sync({});
  }
  revoke_drop_target();
  destroy_a11y();
  if (desktop_menu_host_ != nullptr) {
    desktop_menu_host_->unbind_window_hwnd(options_.surface_id);
    desktop_menu_host_ = nullptr;
  }
  inputs_.detach();
  discard_render_target();
  if (hwnd_ != nullptr && ::IsWindow(hwnd_)) ::DestroyWindow(hwnd_);
  if (d2d_factory_ != nullptr) d2d_factory_->Release();
  if (ole_initialized_) {
    ::OleUninitialize();
    ole_initialized_ = false;
  }
}

void NveWinHostWindow::revoke_drop_target() noexcept {
  if (drop_target_ == nullptr) return;
  static_cast<NveWinDropTarget*>(drop_target_)->detach();
  if (hwnd_ != nullptr && ::IsWindow(hwnd_)) (void)::RevokeDragDrop(hwnd_);
  drop_target_->Release();
  drop_target_ = nullptr;
}

RECT NveWinHostWindow::outer_rect(int width_dips, int height_dips) const noexcept {
  const UINT dpi = hwnd_ != nullptr ? ::GetDpiForWindow(hwnd_) : ::GetDpiForSystem();
  RECT r{0, 0, ::MulDiv(std::max(1, width_dips), static_cast<int>(dpi), 96), ::MulDiv(std::max(1, height_dips), static_cast<int>(dpi), 96)};
  ::AdjustWindowRectExForDpi(&r, kWindowStyle, FALSE, 0, dpi);
  return r;
}

bool NveWinHostWindow::create(HINSTANCE instance, std::string* error) {
  const auto fail = [error](const char* why) {
    if (error != nullptr && error->empty()) *error = why;
    return false;
  };
  if (host_ == nullptr) {
    host_ = NveWinHost::create(WinHostConfig{options_.surface_id, static_cast<float>(std::max(1, options_.width)),
                                             static_cast<float>(std::max(1, options_.height)), 1.0f},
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
  wc.lpfnWndProc = &NveWinHostWindow::static_wnd_proc;
  wc.hInstance = instance;
  wc.hCursor = ::LoadCursorW(nullptr, IDC_ARROW);
  wc.lpszClassName = kWindowClass;
  (void)::RegisterClassExW(&wc);  // a second window reuses the class

  const RECT frame = outer_rect(options_.width, options_.height);
  const std::wstring title = wide(options_.title);
  hwnd_ = ::CreateWindowExW(0, kWindowClass, title.c_str(), kWindowStyle, CW_USEDEFAULT, CW_USEDEFAULT,
                            frame.right - frame.left, frame.bottom - frame.top, nullptr, nullptr, instance, this);
  if (hwnd_ == nullptr) {
    wake_hwnd_.store(nullptr, std::memory_order_release);  // WM_NCCREATE may have published it
    return fail("CreateWindowExW failed");
  }
  // Initialize UIA adapter before `show()` (never inside `WM_GETOBJECT`).
  a11y_ = nve_a11y_win_create(hwnd_, ::GetFocus() == hwnd_ ? 1 : 0, &nve_win_a11y_action_cb, this);
  if (desktop_menu_host_ != nullptr) {
    desktop_menu_host_->bind_window_hwnd(options_.surface_id, hwnd_);
  }
  // Wakes fire on any thread, also inline inside attach / restore_state: always queue them.
  host_->set_wake_poster([this] {
    if (HWND target = wake_hwnd_.load(std::memory_order_acquire); target != nullptr) {
      (void)::PostMessageW(target, WM_APP_WAKE, 0, 0);
    }
  });
  host_->set_on_change([this] { on_change(); });
  host_->set_on_scene_sync([this](const host::RuntimeSceneGuard& g) { sync_a11y_with_guard(g); });
  inputs_.attach(hwnd_, host_.get());
  inputs_.set_on_tab([this](bool reverse) {
    const auto alive = alive_;
    if (host_ == nullptr) return;
    const uint32_t next = host_->step_tab_focus(reverse);
    if (!alive->load(std::memory_order_acquire)) return;
    sync_native_focus(next);
    if (!alive->load(std::memory_order_acquire)) return;
    sync_a11y_now();
  });
  const HRESULT ole_hr = ::OleInitialize(nullptr);
  if (ole_hr == S_OK || ole_hr == S_FALSE) {
    ole_initialized_ = true;
    auto* target = new NveWinDropTarget(hwnd_, host_.get());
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

void NveWinHostWindow::show(int cmd_show) {
  if (hwnd_ == nullptr) return;
  ::ShowWindow(hwnd_, cmd_show);
  ::UpdateWindow(hwnd_);
}

void NveWinHostWindow::attach_desktop_menu(nve::desktop_menu::WinDesktopMenuHost* menu_host) noexcept {
  if (desktop_menu_host_ != nullptr && desktop_menu_host_ != menu_host) {
    desktop_menu_host_->unbind_window_hwnd(options_.surface_id);
  }
  desktop_menu_host_ = menu_host;
  if (desktop_menu_host_ != nullptr && hwnd_ != nullptr) {
    desktop_menu_host_->bind_window_hwnd(options_.surface_id, hwnd_);
  }
}

int NveWinHostWindow::run_message_loop(nve::desktop_menu::WinDesktopMenuHost* menu_host) {
  MSG msg{};
  while (::GetMessageW(&msg, nullptr, 0, 0) > 0) {
    if (menu_host != nullptr && msg.hwnd != nullptr) {
      HWND root_hwnd = ::GetAncestor(msg.hwnd, GA_ROOT);
      if (root_hwnd == nullptr) root_hwnd = msg.hwnd;
      if (HACCEL haccel = menu_host->accelerator_table_for_hwnd(root_hwnd);
          haccel != nullptr && ::TranslateAcceleratorW(root_hwnd, haccel, &msg) != 0) {
        continue;
      }
    }
    ::TranslateMessage(&msg);
    ::DispatchMessageW(&msg);
  }
  return static_cast<int>(msg.wParam);
}

float NveWinHostWindow::dpi_scale() const noexcept {
  const UINT dpi = hwnd_ != nullptr ? ::GetDpiForWindow(hwnd_) : 0u;
  return dpi > 0u ? static_cast<float>(dpi) / 96.0f : 1.0f;
}

float NveWinHostWindow::effective_dpi_scale() const noexcept {
  return (std::isfinite(active_scale_) && active_scale_ > 0.0f) ? active_scale_ : dpi_scale();
}

bool NveWinHostWindow::save_screenshot_bmp(std::string_view out_bmp_path, std::string* out_error) const {
  const WinHostConfig& c = host_->config();
  const auto size = [&c](float dips) { return static_cast<uint32_t>(std::max(1.0f, std::round(dips * c.scale_factor))); };
  return render_visual_tree_to_bmp(host_->visual_tree(), host_->text_measurer(), size(c.width), size(c.height),
                                   c.scale_factor, out_bmp_path, out_error);
}

void NveWinHostWindow::set_title(std::string_view title) {
  options_.title.assign(title);
  if (hwnd_ != nullptr) ::SetWindowTextW(hwnd_, wide(options_.title).c_str());
}

void NveWinHostWindow::set_bounds(int x, int y, int width, int height) {
  if (hwnd_ == nullptr || width <= 0 || height <= 0) return;
  const RECT outer = outer_rect(width, height);  // client DIPs -> outer device pixels, as in `create`
  ::SetWindowPos(hwnd_, nullptr, x, y, outer.right - outer.left, outer.bottom - outer.top, SWP_NOZORDER | SWP_NOACTIVATE);
}

void NveWinHostWindow::focus() {
  if (hwnd_ == nullptr) return;
  ::SetForegroundWindow(hwnd_);
  ::SetFocus(hwnd_);
}

void NveWinHostWindow::close() {
  if (hwnd_ != nullptr && ::IsWindow(hwnd_)) ::DestroyWindow(hwnd_);
}

void NveWinHostWindow::on_change() {
  if (hwnd_ == nullptr) return;
  const Rect damage = host_->take_damage();  // only what changed (hover without app changes: nothing)
  if (!damage.empty()) {
    const float s = effective_dpi_scale();
    const RECT r{px(damage.x, s) - 1, px(damage.y, s) - 1, px(damage.right(), s) + 1, px(damage.bottom(), s) + 1};
    ::InvalidateRect(hwnd_, &r, FALSE);
  }
  schedule_input_sync();
}

void NveWinHostWindow::schedule_input_sync() {
  if (hwnd_ == nullptr || input_sync_posted_ || syncing_inputs_inline_) return;
  input_sync_posted_ = ::PostMessageW(hwnd_, WM_APP_SYNC_INPUTS, 0, 0) != FALSE;
}

void NveWinHostWindow::open_link(const std::string& href) {
  if (!host::openable_link(href)) return;  // http(s) / mailto only
  const std::wstring target = wide(href);
  SHELLEXECUTEINFOW info{};
  info.cbSize = sizeof(info);
  info.fMask = SEE_MASK_ASYNCOK | SEE_MASK_FLAG_NO_UI;  // never block the UI thread
  info.hwnd = hwnd_;
  info.lpVerb = L"open";
  info.lpFile = target.c_str();
  info.nShow = SW_SHOWNORMAL;
  (void)::ShellExecuteExW(&info);
}

bool NveWinHostWindow::ensure_render_target() {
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

void NveWinHostWindow::discard_render_target() noexcept {
  cache_.release();  // its bitmaps belong to the target
  if (render_target_ == nullptr) return;
  render_target_->Release();
  render_target_ = nullptr;
}

void NveWinHostWindow::on_paint() {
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

void NveWinHostWindow::sync_surface_size(float scale_override) {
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
    const ScopedFlag inline_guard(syncing_inputs_inline_);
    host_->set_surface_size(static_cast<float>(w) / scale, static_cast<float>(h) / scale, scale);
    inputs_.sync(scale);  // rescale native EDIT fonts & placement synchronously on WM_DPICHANGED
    sync_a11y_now();
  } else {
    host_->set_surface_size(static_cast<float>(w) / scale, static_cast<float>(h) / scale, scale);
    schedule_input_sync();  // fonts and placement follow the DPI scale
  }
  ::InvalidateRect(hwnd_, nullptr, FALSE);
}

void NveWinHostWindow::on_wheel(WPARAM wparam, LPARAM lparam, bool horizontal) {
  POINT pt{GET_X_LPARAM(lparam), GET_Y_LPARAM(lparam)};  // screen coordinates
  ::ScreenToClient(hwnd_, &pt);
  const bool shift_horizontal = !horizontal && ((GET_KEYSTATE_WPARAM(wparam) & MK_SHIFT) != 0);
  const float notches = static_cast<float>(GET_WHEEL_DELTA_WPARAM(wparam)) / static_cast<float>(WHEEL_DELTA);
  const float step = notches * static_cast<float>(wheel_units(horizontal || shift_horizontal)) * kWheelLineDips;
  // Vertical wheel down (negative) scrolls down (+dy) or right (+dx) when Shift is held;
  // horizontal tilt right (positive WM_MOUSEHWHEEL) scrolls right (+dx).
  const float dx = horizontal ? step : (shift_horizontal ? -step : 0.0f);
  const float dy = (horizontal || shift_horizontal) ? 0.0f : -step;
  (void)host_->wheel_at(dip(pt.x), dip(pt.y), dx, dy);
}

void NveWinHostWindow::sync_native_focus(uint32_t focused_node) {
  if (hwnd_ == nullptr) return;
  if (HWND edit = inputs_.control_for_node(focused_node); edit != nullptr && ::IsWindow(edit)) {
    ::SetFocus(edit);
  } else {
    ::SetFocus(hwnd_);
  }
}

void NveWinHostWindow::on_key(WPARAM wparam, LPARAM lparam, bool pressed) {
  const auto alive = alive_;
  const MappedWinKey mk = map_win32_key(wparam, lparam, pressed);
  const uint32_t prev_focus = host_->focused_node();
  const KeyResult r = host_->handle_key(pressed, mk.key, mk.code, mk.flags, mk.key_code, false);
  if (!alive->load(std::memory_order_acquire)) return;
  if (!r.href.empty()) open_link(r.href);
  if (r.focused_node != prev_focus) {
    sync_native_focus(r.focused_node);
    if (!alive->load(std::memory_order_acquire)) return;
    sync_a11y_now();
  }
}

void NveWinHostWindow::sync_a11y_with_guard(const host::RuntimeSceneGuard& guard) {
  if (a11y_ == nullptr || !nve_a11y_win_is_active(a11y_)) return;
  (void)nve_a11y_win_sync_scene(a11y_, &guard.raw(), &nve_win_scene_resource_lookup,
                                const_cast<host::RuntimeSceneGuard*>(&guard), host_->focused_node(),
                                effective_dpi_scale(), options_.title.c_str());
}

void NveWinHostWindow::sync_a11y_now() {
  if (a11y_ == nullptr || host_ == nullptr || !nve_a11y_win_is_active(a11y_)) return;
  auto guard = host_->session().runtime().acquire_scene();
  if (guard) sync_a11y_with_guard(*guard);
}

void NveWinHostWindow::destroy_a11y() noexcept {
  NveA11yWinHandle* h = std::exchange(a11y_, nullptr);
  if (h != nullptr) nve_a11y_win_destroy(h);
  std::lock_guard<std::mutex> lock(a11y_mu_);
  a11y_actions_.clear();
}

void NveWinHostWindow::enqueue_a11y_action(const NveA11yWinAction& action) {
  QueuedA11yAction q;
  q.node_id = action.node_id;
  q.kind = action.kind;
  q.x = action.x;
  q.y = action.y;
  q.numeric_value = action.numeric_value;
  q.anchor_char = action.anchor_char;
  q.focus_char = action.focus_char;
  if (action.text_ptr != nullptr && action.text_len > 0u) {
    q.text.assign(reinterpret_cast<const char*>(action.text_ptr), action.text_len);
  }
  // Always enqueue + post to the UI thread: `ActionBridge::dispatch` holds its callback-teardown
  // lock, so executing synchronously here could self-deadlock on window destruction or re-enter UIA.
  {
    std::lock_guard<std::mutex> lock(a11y_mu_);
    a11y_actions_.push_back(std::move(q));
  }
  if (HWND target = wake_hwnd_.load(std::memory_order_acquire); target != nullptr) {
    (void)::PostMessageW(target, WM_APP_A11Y_ACTION, 0, 0);
  }
}

void NveWinHostWindow::execute_a11y_action(const QueuedA11yAction& action) {
  const auto alive = alive_;
  if (host_ == nullptr || action.node_id == 0u) return;
  const uint32_t id = action.node_id;
  const WinNodeVisual* v = host_->visual_tree().find(id);
  if (v == nullptr) return;
  const bool disabled = host_->is_node_disabled(id);
  const auto dispatch_target_key = [&](std::string_view key, uint32_t vk) {
    if (disabled) return;
    if (host_->focused_node() != id) {
      (void)host_->set_focused_node(id);
      if (!alive->load(std::memory_order_acquire)) return;
    }
    (void)host_->dispatch_key(id, NVE_INTERACTION_EVENT_KEY_DOWN, key, key, 0u, vk);
  };
  switch (action.kind) {
    case NVE_A11Y_WIN_ACTION_CLICK:
    case NVE_A11Y_WIN_ACTION_EXPAND:
    case NVE_A11Y_WIN_ACTION_COLLAPSE:
      if (disabled) break;
      if (action.kind == NVE_A11Y_WIN_ACTION_CLICK && !v->wants(NVE_INTERACTION_EVENT_PRESS) &&
          host::openable_link(v->href)) {
        open_link(v->href);
      } else {
        (void)host_->simulate_press(id, v->local.width * 0.5f, v->local.height * 0.5f);
      }
      break;
    case NVE_A11Y_WIN_ACTION_FOCUS:
      if (disabled) break;
      (void)host_->set_focused_node(id);
      if (!alive->load(std::memory_order_acquire)) return;
      sync_native_focus(host_->focused_node());
      if (!alive->load(std::memory_order_acquire)) return;
      sync_a11y_now();
      break;
    case NVE_A11Y_WIN_ACTION_BLUR:
      if (host_->focused_node() == id) {
        (void)host_->set_focused_node(0u);
        if (!alive->load(std::memory_order_acquire)) return;
        sync_native_focus(0u);
        if (!alive->load(std::memory_order_acquire)) return;
        sync_a11y_now();
      }
      break;
    case NVE_A11Y_WIN_ACTION_SET_VALUE:
      if (disabled || (v->kind == host::NodeKind::TextInput && v->input.read_only)) break;
      (void)host_->dispatch_text_change(id, (v->kind == host::NodeKind::TextInput && !v->input.multiline)
                                                ? sanitize_single_line(action.text)
                                                : action.text);
      break;
    case NVE_A11Y_WIN_ACTION_SET_NUMERIC_VALUE:
      if (!disabled) {
        if (const std::string formatted = format_numeric_value(action.numeric_value); !formatted.empty()) {
          (void)host_->dispatch_text_change(id, formatted);
        }
      }
      break;
    case NVE_A11Y_WIN_ACTION_REPLACE_SELECTED_TEXT: {
      if (disabled || v->kind != host::NodeKind::TextInput || v->input.read_only) break;
      const bool multiline = v->input.multiline;
      const std::string replacement = multiline ? action.text : sanitize_single_line(action.text);
      const std::wstring wcur = wide(v->input.value);
      size_t lo = wcur.size(), hi = wcur.size();
      if (HWND edit = inputs_.control_for_node(id); edit != nullptr && ::IsWindow(edit)) {
        DWORD s0 = 0u, s1 = 0u;
        ::SendMessageW(edit, EM_GETSEL, reinterpret_cast<WPARAM>(&s0), reinterpret_cast<LPARAM>(&s1));
        const size_t raw_lo = std::min(s0, s1), raw_hi = std::max(s0, s1);
        lo = std::min(multiline ? lf_utf16_offset_from_crlf(v->input.value, raw_lo) : raw_lo, wcur.size());
        hi = std::min(multiline ? lf_utf16_offset_from_crlf(v->input.value, raw_hi) : raw_hi, wcur.size());
      }
      std::wstring wnext;
      wnext.append(wcur.data(), lo);
      wnext.append(wide(replacement));
      wnext.append(wcur.data() + hi, wcur.size() - hi);
      if (host_->focused_node() != id) {
        (void)host_->set_focused_node(id);
        if (!alive->load(std::memory_order_acquire)) return;
        sync_native_focus(host_->focused_node());
        if (!alive->load(std::memory_order_acquire)) return;
      }
      (void)host_->dispatch_text_change(id, narrow(wnext));
      break;
    }
    case NVE_A11Y_WIN_ACTION_SET_TEXT_SELECTION: {
      if (disabled || v->kind != host::NodeKind::TextInput) break;
      const size_t a16_lf = utf16_offset_for_char_index(v->input.value, action.anchor_char);
      const size_t f16_lf = utf16_offset_for_char_index(v->input.value, action.focus_char);
      const size_t a16 = v->input.multiline ? crlf_utf16_offset_from_lf(v->input.value, a16_lf) : a16_lf;
      const size_t f16 = v->input.multiline ? crlf_utf16_offset_from_lf(v->input.value, f16_lf) : f16_lf;
      if (host_->focused_node() != id) {
        (void)host_->set_focused_node(id);
        if (!alive->load(std::memory_order_acquire)) return;
        sync_native_focus(host_->focused_node());
        if (!alive->load(std::memory_order_acquire)) return;
      }
      if (HWND edit = inputs_.control_for_node(id); edit != nullptr && ::IsWindow(edit)) {
        ::SendMessageW(edit, EM_SETSEL, static_cast<WPARAM>(std::min(a16, f16)),
                       static_cast<LPARAM>(std::max(a16, f16)));
      }
      sync_a11y_now();
      break;
    }
    case NVE_A11Y_WIN_ACTION_SCROLL_INTO_VIEW:
      if (host_->scroll_into_view(id) && alive->load(std::memory_order_acquire)) sync_a11y_now();
      break;
    case NVE_A11Y_WIN_ACTION_SET_SCROLL_OFFSET:
      (void)host_->dispatch_scroll(id, action.x, action.y);
      break;
    case NVE_A11Y_WIN_ACTION_SCROLL_BY:
      (void)host_->dispatch_scroll(id, v->scroll_x + action.x, v->scroll_y + action.y);
      break;
    case NVE_A11Y_WIN_ACTION_INCREMENT: dispatch_target_key("ArrowUp", VK_UP); break;
    case NVE_A11Y_WIN_ACTION_DECREMENT: dispatch_target_key("ArrowDown", VK_DOWN); break;
    case NVE_A11Y_WIN_ACTION_SHOW_CONTEXT_MENU: dispatch_target_key("ContextMenu", VK_APPS); break;
    default: break;
  }
}

void NveWinHostWindow::drain_a11y_actions() {
  const auto alive = alive_;
  std::vector<QueuedA11yAction> batch;
  {
    std::lock_guard<std::mutex> lock(a11y_mu_);
    batch.swap(a11y_actions_);
  }
  for (const QueuedA11yAction& action : batch) {
    if (!alive->load(std::memory_order_acquire) || hwnd_ == nullptr) break;
    execute_a11y_action(action);
  }
}

LRESULT CALLBACK NveWinHostWindow::static_wnd_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam) {
  NveWinHostWindow* self = nullptr;
  if (msg == WM_NCCREATE) {
    self = static_cast<NveWinHostWindow*>(reinterpret_cast<const CREATESTRUCTW*>(lparam)->lpCreateParams);
    ::SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(self));
    self->hwnd_ = hwnd;
    self->wake_hwnd_.store(hwnd, std::memory_order_release);
  } else {
    self = reinterpret_cast<NveWinHostWindow*>(::GetWindowLongPtrW(hwnd, GWLP_USERDATA));
  }
  return self != nullptr ? self->handle_message(hwnd, msg, wparam, lparam) : ::DefWindowProcW(hwnd, msg, wparam, lparam);
}

LRESULT NveWinHostWindow::handle_message(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam) {
  if (host_ == nullptr) return ::DefWindowProcW(hwnd, msg, wparam, lparam);  // WM_NCCREATE .. create()'s end
  switch (msg) {
    case WM_ERASEBKGND: return 1;
    case WM_PAINT: on_paint(); return 0;
    case WM_SIZE:
      if (!in_dpi_change_) sync_surface_size();
      return 0;
    case WM_DPICHANGED: {
      const UINT new_dpi = static_cast<UINT>(HIWORD(wparam));
      const float new_scale = new_dpi > 0u ? static_cast<float>(new_dpi) / 96.0f : dpi_scale();
      active_scale_ = new_scale;
      {
        const ScopedFlag dpi_guard(in_dpi_change_);
        if (const auto* suggested = reinterpret_cast<const RECT*>(lparam); suggested != nullptr) {
          const int sw = static_cast<int>(suggested->right - suggested->left);
          const int sh = static_cast<int>(suggested->bottom - suggested->top);
          if (sw > 0 && sh > 0) {
            ::SetWindowPos(hwnd_, nullptr, suggested->left, suggested->top, sw, sh, SWP_NOZORDER | SWP_NOACTIVATE);
          }
        }
        sync_surface_size(new_scale);  // (WM_SIZE may not fire when the pixel size is unchanged)
      }
      if (on_dpi_changed_) on_dpi_changed_(static_cast<uint32_t>(new_dpi));
      return 0;
    }
    case WM_SETTINGCHANGE: {
      if (on_setting_change_) {
        std::string param_utf8;
        if (lparam != 0) {
          const auto* raw = reinterpret_cast<LPCWSTR>(lparam);
          const size_t len = std::wcslen(raw);
          if (const auto u8 = host::utf16_to_utf8(
                  std::u16string_view(reinterpret_cast<const char16_t*>(raw), len));
              u8.has_value()) {
            param_utf8 = *u8;
          }
        }
        on_setting_change_(param_utf8);
      }
      return 0;
    }
    case WM_APP_WAKE: (void)host_->pump(); return 0;
    case WM_APP_SYNC_INPUTS:
      input_sync_posted_ = false;
      inputs_.sync(effective_dpi_scale());
      return 0;
    case WM_APP_A11Y_ACTION: drain_a11y_actions(); return 0;
    case WM_GETOBJECT:
      if (a11y_ != nullptr && nve_a11y_win_wants_wm_getobject(static_cast<intptr_t>(lparam))) {
        if (!nve_a11y_win_is_active(a11y_)) {
          nve_a11y_win_activate(a11y_);
          sync_a11y_now();
        }
        intptr_t res = 0;
        if (nve_a11y_win_handle_wm_getobject(a11y_, static_cast<uintptr_t>(wparam), static_cast<intptr_t>(lparam),
                                             &res)) {
          return static_cast<LRESULT>(res);
        }
      }
      break;
    case WM_SETFOCUS:
    case WM_EXITMENULOOP:
    case WM_EXITSIZEMOVE:
      if (a11y_ != nullptr) nve_a11y_win_set_window_focus(a11y_, 1);
      break;
    case WM_KILLFOCUS:
      // Moving focus to a child native `EDIT` control keeps focus inside this top-level window.
      if (wparam != 0 && ::IsChild(hwnd_, reinterpret_cast<HWND>(wparam))) break;
      if (a11y_ != nullptr) nve_a11y_win_set_window_focus(a11y_, 0);
      break;
    case WM_ENTERMENULOOP:
    case WM_ENTERSIZEMOVE:
      if (a11y_ != nullptr) nve_a11y_win_set_window_focus(a11y_, 0);
      break;
    case WM_KEYDOWN:
    case WM_SYSKEYDOWN: on_key(wparam, lparam, true); return 0;
    case WM_KEYUP:
    case WM_SYSKEYUP: on_key(wparam, lparam, false); return 0;
    case WM_LBUTTONDOWN: {
      const auto alive = alive_;
      const float x = dip(GET_X_LPARAM(lparam)), y = dip(GET_Y_LPARAM(lparam));
      ::SetFocus(hwnd_);    // clicking the surface blurs a focused text input (may destroy `this`)
      if (!alive->load(std::memory_order_acquire)) return 0;
      ::SetCapture(hwnd_);  // the release arrives here even outside the window
      const uint32_t focus_id = host_->focus_target(x, y);
      const bool focus_changed = host_->set_focused_node(focus_id);
      if (!alive->load(std::memory_order_acquire)) return 0;
      if (focus_changed) sync_a11y_now();
      (void)host_->pointer_down(x, y);
      return 0;
    }
    case WM_LBUTTONUP: {
      const auto alive = alive_;
      ::ReleaseCapture();
      const PressResult r = host_->pointer_up(dip(GET_X_LPARAM(lparam)), dip(GET_Y_LPARAM(lparam)));
      if (!alive->load(std::memory_order_acquire)) return 0;
      if (!r.href.empty()) open_link(r.href);
      return 0;
    }
    case WM_MOUSEWHEEL: on_wheel(wparam, lparam, false); return 0;
    case WM_MOUSEHWHEEL: on_wheel(wparam, lparam, true); return 0;
    case WM_MOUSEMOVE:
      if (!tracking_leave_) {
        TRACKMOUSEEVENT tme{sizeof(TRACKMOUSEEVENT), TME_LEAVE, hwnd_, 0};
        tracking_leave_ = ::TrackMouseEvent(&tme) != FALSE;
      }
      host_->pointer_move(dip(GET_X_LPARAM(lparam)), dip(GET_Y_LPARAM(lparam)));
      return 0;
    case WM_MOUSELEAVE:
      tracking_leave_ = false;
      host_->pointer_leave();
      return 0;
    case WM_SETCURSOR:
      if (reinterpret_cast<HWND>(wparam) == hwnd_ && LOWORD(lparam) == HTCLIENT) {
        POINT pt{};  // where the cursor is now (not the last WM_MOUSEMOVE)
        if (::GetCursorPos(&pt) && ::ScreenToClient(hwnd_, &pt)) {
          ::SetCursor(::LoadCursorW(nullptr, system_cursor(host_->cursor_at(dip(pt.x), dip(pt.y)))));
          return TRUE;
        }
      }
      break;  // child EDITs and the frame set their own
    case WM_COMMAND:
      if (inputs_.on_command(wparam, lparam)) return 0;
      if (desktop_menu_host_ != nullptr &&
          desktop_menu_host_->handle_window_message(options_.surface_id, hwnd, msg, wparam, lparam)) {
        return 0;
      }
      break;
    case nve::desktop_menu::kWmNveShowContextMenu:
    case nve::desktop_menu::kWmNveTrayCallback:
    case nve::desktop_menu::kWmNveMenuInvoke:
      if (desktop_menu_host_ != nullptr &&
          desktop_menu_host_->handle_window_message(options_.surface_id, hwnd, msg, wparam, lparam)) {
        return 0;
      }
      break;
    case WM_CTLCOLOREDIT:
    case WM_CTLCOLORSTATIC:  // read-only / disabled EDITs
      if (HBRUSH brush = inputs_.on_ctl_color(reinterpret_cast<HDC>(wparam), reinterpret_cast<HWND>(lparam))) {
        return reinterpret_cast<LRESULT>(brush);
      }
      break;
    case WM_CLOSE:
      if (!on_close_request_ || on_close_request_(options_.surface_id)) ::DestroyWindow(hwnd_);
      return 0;
    case WM_DESTROY: {
      alive_->store(false, std::memory_order_release);
      wake_hwnd_.store(nullptr, std::memory_order_release);  // later wakes are dropped
      host_->set_on_change({});      // no repaint / overlay resync from here on
      host_->set_on_scene_sync({});  // no UIA sync during teardown
      revoke_drop_target();          // revoke OLE IDropTarget before destroying HWND
      destroy_a11y();                // detach UIA action callbacks before destroying HWND
      if (desktop_menu_host_ != nullptr) {
        desktop_menu_host_->unbind_window_hwnd(options_.surface_id);
        desktop_menu_host_ = nullptr;
      }
      inputs_.detach();              // destroying EDITs raises EN_KILLFOCUS: ignored once detached
      discard_render_target();
      hwnd_ = nullptr;
      // `on_destroy` may delete `this` (window manager): detach it from the HWND first so the
      // trailing WM_NCDESTROY never reaches a dead object, and touch no member afterwards.
      ::SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
      const auto on_destroy = on_destroy_;
      const bool quit = options_.quit_on_destroy;
      const uint32_t sid = options_.surface_id;
      if (on_destroy) on_destroy(sid);
      if (quit) ::PostQuitMessage(0);
      return 0;
    }
    default: break;
  }
  return ::DefWindowProcW(hwnd, msg, wparam, lparam);
}

}  // namespace nve::win

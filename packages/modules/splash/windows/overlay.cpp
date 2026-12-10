#include <nv/splash/windows/overlay.h>

#include <algorithm>
#include <cmath>
#include <cstdlib>

#if defined(_WIN32)

namespace {

constexpr wchar_t kOverlayClassName[] = L"NvSplashOverlayWindow";
constexpr UINT_PTR kAnimTimerId = 0x5350u;
constexpr UINT kAnimTimerIntervalMs = 16u;

using GetDpiForWindowFn = UINT(WINAPI*)(HWND);

uint32_t query_window_dpi(HWND hwnd) noexcept {
  static GetDpiForWindowFn fn = []() -> GetDpiForWindowFn {
    HMODULE user32 = GetModuleHandleW(L"user32.dll");
    if (!user32) return nullptr;
    FARPROC proc = GetProcAddress(user32, "GetDpiForWindow");
    return reinterpret_cast<GetDpiForWindowFn>(reinterpret_cast<void*>(proc));
  }();
  if (fn != nullptr && hwnd != nullptr) {
    const UINT dpi = fn(hwnd);
    if (dpi > 0u) return static_cast<uint32_t>(dpi);
  }
  return 96u;
}

COLORREF rgba_to_colorref(uint32_t rgba) noexcept {
  const BYTE r = static_cast<BYTE>((rgba >> 24u) & 0xFFu);
  const BYTE g = static_cast<BYTE>((rgba >> 16u) & 0xFFu);
  const BYTE b = static_cast<BYTE>((rgba >> 8u) & 0xFFu);
  return RGB(r, g, b);
}

}  // namespace

struct NvWinSplashOverlay {
  NvSplashWinHost* core = nullptr;
  HWND parent = nullptr;
  HWND hwnd = nullptr;
  HBRUSH bg_brush = nullptr;
  HBITMAP icon_bitmap = nullptr;
  int32_t icon_pixel_width = 0;
  int32_t icon_pixel_height = 0;
  uint32_t image_width_dp = NV_DEFAULT_IMAGE_WIDTH_DP;
  float current_opacity = 1.0f;
  float current_scale = 1.0f;
  bool timer_active = false;

  void compute_icon_dip_rect(
      float viewport_w_dip,
      float viewport_h_dip,
      uint8_t& out_has_rect,
      float& out_x,
      float& out_y,
      float& out_w,
      float& out_h) const noexcept {
    if (icon_bitmap == nullptr || icon_pixel_width <= 0 || icon_pixel_height <= 0) {
      out_has_rect = 0u;
      out_x = out_y = out_w = out_h = 0.0f;
      return;
    }
    const float max_w = viewport_w_dip * 0.9f;
    const float target_w = std::min(static_cast<float>(image_width_dp), max_w);
    const float aspect =
        static_cast<float>(icon_pixel_height) / static_cast<float>(icon_pixel_width);
    const float target_h = target_w * aspect;
    out_has_rect = 1u;
    out_w = target_w;
    out_h = target_h;
    out_x = (viewport_w_dip - target_w) * 0.5f;
    out_y = (viewport_h_dip - target_h) * 0.5f;
  }

  void apply_sample(const NvSplashExitSample& sample) noexcept {
    current_opacity = sample.opacity;
    current_scale = sample.scale;
    if (hwnd == nullptr) return;
    const BYTE alpha = static_cast<BYTE>(
        std::clamp(static_cast<int>(std::lround(sample.opacity * 255.0f)), 0, 255));
    SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
    InvalidateRect(hwnd, nullptr, FALSE);
  }

  void stop_timer() noexcept {
    if (timer_active && hwnd != nullptr) {
      KillTimer(hwnd, kAnimTimerId);
    }
    timer_active = false;
  }

  void destroy_window() noexcept {
    stop_timer();
    if (hwnd != nullptr) {
      DestroyWindow(hwnd);
      hwnd = nullptr;
    }
  }

  void paint(HDC hdc) const noexcept {
    RECT rc{};
    GetClientRect(hwnd, &rc);
    if (bg_brush != nullptr) {
      FillRect(hdc, &rc, bg_brush);
    }
    if (icon_bitmap == nullptr || icon_pixel_width <= 0 || icon_pixel_height <= 0) {
      return;
    }
    const uint32_t dpi = query_window_dpi(parent != nullptr ? parent : hwnd);
    const float vw_dip = nv_splash_win_px_to_dip(rc.right - rc.left, dpi);
    const float vh_dip = nv_splash_win_px_to_dip(rc.bottom - rc.top, dpi);
    uint8_t has_rect = 0u;
    float ix = 0.0f, iy = 0.0f, iw = 0.0f, ih = 0.0f;
    compute_icon_dip_rect(vw_dip, vh_dip, has_rect, ix, iy, iw, ih);
    if (has_rect == 0u) return;

    const float scale_dpi = static_cast<float>(dpi) / 96.0f;
    const float drawn_w = iw * current_scale * scale_dpi;
    const float drawn_h = ih * current_scale * scale_dpi;
    const int dst_w = std::max(1, static_cast<int>(std::lround(drawn_w)));
    const int dst_h = std::max(1, static_cast<int>(std::lround(drawn_h)));
    const int dst_x = ((rc.right - rc.left) - dst_w) / 2;
    const int dst_y = ((rc.bottom - rc.top) - dst_h) / 2;

    HDC mem_dc = CreateCompatibleDC(hdc);
    if (mem_dc != nullptr) {
      HGDIOBJ old_bmp = SelectObject(mem_dc, icon_bitmap);
      SetStretchBltMode(hdc, HALFTONE);
      StretchBlt(hdc, dst_x, dst_y, dst_w, dst_h, mem_dc, 0, 0, icon_pixel_width, icon_pixel_height,
                 SRCCOPY);
      SelectObject(mem_dc, old_bmp);
      DeleteDC(mem_dc);
    }
  }

  static LRESULT CALLBACK wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    auto* self = reinterpret_cast<NvWinSplashOverlay*>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
    if (msg == WM_NCCREATE) {
      const auto* cs = reinterpret_cast<const CREATESTRUCTW*>(lp);
      SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(cs->lpCreateParams));
      return TRUE;
    }
    if (self == nullptr) return DefWindowProcW(hwnd, msg, wp, lp);

    switch (msg) {
      case WM_ERASEBKGND:
        return 1;
      case WM_PAINT: {
        PAINTSTRUCT ps{};
        HDC hdc = BeginPaint(hwnd, &ps);
        if (hdc != nullptr) {
          self->paint(hdc);
        }
        EndPaint(hwnd, &ps);
        return 0;
      }
      case WM_TIMER: {
        if (wp == kAnimTimerId && self->core != nullptr) {
          NvSplashExitSample sample{};
          if (nv_splash_win_tick(self->core, &sample) == NV_SPLASH_OK) {
            self->apply_sample(sample);
            if (sample.finished != 0u) {
              self->destroy_window();
            }
          } else {
            self->destroy_window();
          }
          return 0;
        }
        break;
      }
      default:
        break;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
  }

  static void on_hide_start_cb(
      void* user_data, uint8_t /*kind*/, uint32_t /*duration_ms*/, uint32_t /*scale_x1000*/) {
    auto* self = static_cast<NvWinSplashOverlay*>(user_data);
    if (self == nullptr || self->hwnd == nullptr) return;
    if (!self->timer_active) {
      self->timer_active = (SetTimer(self->hwnd, kAnimTimerId, kAnimTimerIntervalMs, nullptr) != 0);
    }
  }

  static void on_hide_complete_cb(void* user_data) {
    auto* self = static_cast<NvWinSplashOverlay*>(user_data);
    if (self != nullptr) {
      self->destroy_window();
    }
  }

  static int on_query_metrics_cb(void* user_data, NvSplashMetricsData* out_metrics) {
    auto* self = static_cast<NvWinSplashOverlay*>(user_data);
    if (self == nullptr || out_metrics == nullptr || self->parent == nullptr) return 0;

    RECT client{};
    if (!GetClientRect(self->parent, &client)) return 0;
    const uint32_t dpi = query_window_dpi(self->parent);
    const float vw_dip = nv_splash_win_px_to_dip(client.right - client.left, dpi);
    const float vh_dip = nv_splash_win_px_to_dip(client.bottom - client.top, dpi);

    out_metrics->viewport_width = vw_dip;
    out_metrics->viewport_height = vh_dip;
    self->compute_icon_dip_rect(
        vw_dip,
        vh_dip,
        out_metrics->has_icon_rect,
        out_metrics->icon_x,
        out_metrics->icon_y,
        out_metrics->icon_width,
        out_metrics->icon_height);
    return 1;
  }
};

namespace {

void register_overlay_window_class(HINSTANCE hinst) noexcept {
  WNDCLASSEXW wc{};
  wc.cbSize = sizeof(wc);
  wc.style = CS_HREDRAW | CS_VREDRAW;
  wc.lpfnWndProc = &NvWinSplashOverlay::wnd_proc;
  wc.hInstance = hinst;
  wc.lpszClassName = kOverlayClassName;
  (void)RegisterClassExW(&wc);
}

}  // namespace

NvWinSplashOverlay* nv_win_splash_overlay_create(
    NvSplashWinHost* core, HWND parent_hwnd, const NvWinSplashOverlayConfig* config) {
  if (core == nullptr || parent_hwnd == nullptr || config == nullptr) return nullptr;

  (void)nv_splash_win_configure(
      core,
      config->background_rgba,
      config->dark_background_rgba,
      config->image_width_dp,
      config->hold_manual);
  (void)nv_splash_win_refresh_reduced_motion(core);

  auto* overlay = new NvWinSplashOverlay();
  overlay->core = core;
  overlay->parent = parent_hwnd;
  overlay->icon_bitmap = config->icon_bitmap;
  overlay->icon_pixel_width = config->icon_pixel_width;
  overlay->icon_pixel_height = config->icon_pixel_height;
  overlay->image_width_dp = config->image_width_dp;
  const uint32_t bg = config->dark_mode ? config->dark_background_rgba : config->background_rgba;
  overlay->bg_brush = CreateSolidBrush(rgba_to_colorref(bg));

  HINSTANCE hinst = GetModuleHandleW(nullptr);
  register_overlay_window_class(hinst);

  RECT rc{};
  GetClientRect(parent_hwnd, &rc);
  overlay->hwnd = CreateWindowExW(
      WS_EX_LAYERED,
      kOverlayClassName,
      L"",
      WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
      0,
      0,
      rc.right - rc.left,
      rc.bottom - rc.top,
      parent_hwnd,
      nullptr,
      hinst,
      overlay);
  if (overlay->hwnd != nullptr) {
    SetLayeredWindowAttributes(overlay->hwnd, 0, 255, LWA_ALPHA);
    SetWindowPos(overlay->hwnd, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
  }

  NvSplashWinPresenter presenter{};
  presenter.user_data = overlay;
  presenter.on_hide_start = &NvWinSplashOverlay::on_hide_start_cb;
  presenter.on_hide_complete = &NvWinSplashOverlay::on_hide_complete_cb;
  presenter.on_query_metrics = &NvWinSplashOverlay::on_query_metrics_cb;
  nv_splash_win_set_presenter(core, &presenter);
  return overlay;
}

void nv_win_splash_overlay_destroy(NvWinSplashOverlay* overlay) {
  if (overlay == nullptr) return;
  if (overlay->core != nullptr) {
    nv_splash_win_set_presenter(overlay->core, nullptr);
  }
  overlay->destroy_window();
  if (overlay->bg_brush != nullptr) {
    DeleteObject(overlay->bg_brush);
    overlay->bg_brush = nullptr;
  }
  delete overlay;
}

void nv_win_splash_overlay_sync_bounds(NvWinSplashOverlay* overlay) {
  if (overlay == nullptr || overlay->parent == nullptr || overlay->hwnd == nullptr) return;
  RECT rc{};
  if (GetClientRect(overlay->parent, &rc)) {
    SetWindowPos(
        overlay->hwnd,
        HWND_TOP,
        0,
        0,
        rc.right - rc.left,
        rc.bottom - rc.top,
        SWP_NOACTIVATE);
  }
}

void nv_win_splash_overlay_dismiss_immediately(NvWinSplashOverlay* overlay) {
  if (overlay == nullptr) return;
  overlay->destroy_window();
  if (overlay->core != nullptr) {
    (void)nv_splash_win_complete_hide(overlay->core);
  }
}

#else

struct NvWinSplashOverlay {
  NvSplashWinHost* core = nullptr;
};

NvWinSplashOverlay* nv_win_splash_overlay_create(
    NvSplashWinHost* core, void* /*parent_hwnd*/, const NvWinSplashOverlayConfig* config) {
  if (core == nullptr || config == nullptr) return nullptr;
  (void)nv_splash_win_configure(
      core,
      config->background_rgba,
      config->dark_background_rgba,
      config->image_width_dp,
      config->hold_manual);
  auto* overlay = new NvWinSplashOverlay();
  overlay->core = core;
  return overlay;
}

void nv_win_splash_overlay_destroy(NvWinSplashOverlay* overlay) {
  delete overlay;
}

void nv_win_splash_overlay_sync_bounds(NvWinSplashOverlay* /*overlay*/) {}

void nv_win_splash_overlay_dismiss_immediately(NvWinSplashOverlay* overlay) {
  if (overlay != nullptr && overlay->core != nullptr) {
    (void)nv_splash_win_complete_hide(overlay->core);
  }
}

#endif  // _WIN32

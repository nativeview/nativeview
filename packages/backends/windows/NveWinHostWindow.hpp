// Win32 + Direct2D / DirectWrite host window and the painting API (Windows only).
#pragma once

#if !defined(_WIN32)
#error "NveWinHostWindow.hpp is Windows-only"
#endif

#include "NveWinHost.hpp"
#include "NveWinTextInputs.hpp"

#include <nve/canvas/draw_list.hpp>
#include <nve/svg/svg.hpp>

#include <d2d1_1.h>
#include <windows.h>
#include <wrl/client.h>

#include <atomic>
#include <cstdint>
#include <functional>
#include <list>
#include <memory>
#include <mutex>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

struct IDropTarget;
struct IWICImagingFactory;

namespace nve::win {

enum class WinA11yActionKind : uint32_t {
  Unknown = 0,
  Click = 1,
  Focus = 2,
  Blur = 3,
  SetValue = 4,
  SetNumericValue = 5,
  ReplaceSelectedText = 6,
  SetTextSelection = 7,
  ScrollIntoView = 8,
  ScrollBy = 9,
  SetScrollOffset = 10,
  Increment = 11,
  Decrement = 12,
  Expand = 13,
  Collapse = 14,
  ShowContextMenu = 15,
};

struct WinA11yAction {
  uint32_t node_id = 0u;
  WinA11yActionKind kind = WinA11yActionKind::Unknown;
  float x = 0.0f;
  float y = 0.0f;
  double numeric_value = 0.0;
  size_t anchor_char = 0u;
  size_t focus_char = 0u;
  std::string text;
};

/// Abstract Win32 UI Automation provider injected by host shells so `packages/backends/windows`
/// stays free of `packages/modules/accessibility/windows`.
class WinA11yProvider {
 public:
  virtual ~WinA11yProvider() = default;
  [[nodiscard]] virtual bool is_active() const noexcept = 0;
  virtual void activate() noexcept = 0;
  [[nodiscard]] virtual bool wants_wm_getobject(LPARAM lparam) const noexcept = 0;
  virtual bool handle_wm_getobject(WPARAM wparam, LPARAM lparam, LRESULT* out_result) noexcept = 0;
  virtual void set_window_focus(bool focused) noexcept = 0;
  virtual void sync_scene(const host::RuntimeSceneGuard& guard, uint32_t focused_node_id,
                          float scale_factor, const char* window_title_utf8) noexcept = 0;
};

using WinA11yActionSink = std::function<void(WinA11yAction)>;
using WinA11yProviderFactory = std::function<std::unique_ptr<WinA11yProvider>(
    HWND hwnd, bool is_focused, WinA11yActionSink on_action)>;

/// Hook for external `WNDPROC` handlers (e.g. Win32 desktop menu / tray subclassing).
/// Return `true` (and optionally write `*out_result`) to consume the message before `DefWindowProcW`.
using WinMessageHook = std::function<bool(uint32_t surface_id, HWND hwnd, UINT msg,
                                          WPARAM wparam, LPARAM lparam, LRESULT* out_result)>;

/// Pre-dispatch `MSG` filter for `run_message_loop` (e.g. Win32 menu accelerator translation).
using WinMessageTranslator = std::function<bool(MSG& msg)>;

/// Runtime wake (any thread) -> `NveWinHost::pump()` on the UI thread.
inline constexpr UINT WM_APP_WAKE = WM_APP + 1u;
/// Re-place the native `EDIT` overlays after the visual tree changed (coalesced, never inline).
inline constexpr UINT WM_APP_SYNC_INPUTS = WM_APP + 2u;
/// UIA assistive-technology action marshaled from a COM worker thread onto the UI thread.
inline constexpr UINT WM_APP_A11Y_ACTION = WM_APP + 3u;

struct WinHostWindowOptions {
  std::string title{"NVE Windows Host Shell"};
  int width = 640;  // client DIPs
  int height = 420;
  uint32_t surface_id = 1u;
  bool quit_on_destroy = true;
  bool borderless_flyout = false;
  bool tool_window = false;
  bool always_on_top = false;
  uint8_t material = 0u;
};

/// Optional shell-injected hooks for platform flyout styling, multi-monitor coordinate conversion,
/// and UIA accessibility provider construction.
struct WinWindowHooks {
  std::function<void(HWND hwnd, const WinHostWindowOptions& opts)> apply_window_style;
  std::function<void(float lx, float ly, float lw, float lh,
                     int32_t* out_x, int32_t* out_y, int32_t* out_w, int32_t* out_h,
                     uint32_t* out_dpi)> logical_rect_to_physical;
  WinA11yProviderFactory create_a11y_provider;
};

/// Device resources of ONE render target, owned next to it (window member, screenshot local) and
/// released deterministically with it: WIC-decoded bitmaps (bounded LRU, own WIC factory) and
/// per-node DirectWrite layouts (rebuilt when text / style / box change, dropped with the node).
/// UI-thread only.
/// One `nve.svg` shape recorded in `viewBox` space: its geometry (fill mode baked in) and its
/// untinted paints (`svg::tinted` applies a node's tint when painting).
struct SvgShape {
  Microsoft::WRL::ComPtr<ID2D1PathGeometry> geometry;
  svg::Paint paint;
};

/// A node's picture as Direct2D geometry, valid for the picture's `content_hash`.
struct SvgGeometry {
  uint64_t content_hash = 0u;
  svg::picture::Header header{};
  std::vector<SvgShape> shapes;
};

class D2DPaintCache {
 public:
  D2DPaintCache() = default;
  ~D2DPaintCache() { release(); }
  D2DPaintCache(const D2DPaintCache&) = delete;
  D2DPaintCache& operator=(const D2DPaintCache&) = delete;

  /// Bitmap of `src` on `rt` (decoded on a miss; `nullptr` when it does not decode or is not a
  /// local / inline image). Borrowed until `release()` or eviction.
  ID2D1Bitmap* bitmap(ID2D1RenderTarget* rt, const WinImageSource& src);
  /// Layout of node `node`'s `text` in a `width` x `height` box. Borrowed until the next call
  /// for the node or `prune`.
  IDWriteTextLayout* layout(const DirectWriteTextMeasurer& m, uint32_t node, std::string_view text,
                            const TextPaint& style, float width, float height,
                            std::span<const WinTextRun> runs = {});
  /// Cached solid color brush owned by `rt` for `rgba` scaled by `alpha` (reused across repaints;
  /// evicted cleanly on target change or `release()`).
  ID2D1SolidColorBrush* solid_brush(ID2D1RenderTarget* rt, uint32_t rgba, float alpha = 1.0f);
  /// Paints node `n`'s outer box shadows around its border box `r` (or its `inset` ones into its
  /// padding box `r`) rounded by `radius` on `dc`, `rt`'s device context, through Direct2D effects
  /// (`NveWinD2DShadow.cpp`).
  void paint_shadows(ID2D1RenderTarget* rt, ID2D1DeviceContext* dc, const WinNodeVisual& n, const Rect& r, float radius,
                     bool inset);
  /// Node `node`'s `nve.svg` picture as one `ID2D1PathGeometry` per shape, rebuilt only when the
  /// picture's `content_hash` changes (tints resolve `currentColor` at paint time; geometry and the round stroke
  /// style are factory resources, so a render-target change keeps them). `nullptr` for a
  /// malformed picture.
  const SvgGeometry* svg(ID2D1Factory* factory, uint32_t node, std::span<const uint8_t> bytes);
  /// Round-capped, round-joined stroke style of `factory` (SVG `stroke-linecap="round"`).
  ID2D1StrokeStyle* round_stroke(ID2D1Factory* factory);
  /// Drops layouts, shadows and svg geometry of nodes `tree` no longer has.
  void prune(const NveWinVisualTree& tree);
  /// Drops everything (the target was lost or is being destroyed).
  void release() noexcept;

 private:
  struct Layout {
    IDWriteTextLayout* layout = nullptr;
    std::string text;
    TextPaint style;
    std::vector<WinTextRun> runs;
    float width = 0.0f;
    float height = 0.0f;
  };
  /// Effect graphs of one node's outer or inset shadows for the box size, radius and shadows they
  /// were built for (box origin at 0, 0).
  struct ShadowGraphs {
    float width = -1.0f;
    float height = -1.0f;
    float radius = 0.0f;
    std::vector<host::BoxShadow> shadows;
    std::vector<Microsoft::WRL::ComPtr<ID2D1Effect>> effects;  // in `shadows` order (painted reversed)
  };
  struct NodeShadows {
    ShadowGraphs outer;  // around the border box
    ShadowGraphs inset;  // into the padding box
  };
  static void evict_bitmap(uintptr_t handle, void* ctx) noexcept;
  void clear_bitmaps() noexcept;
  void bind_target(ID2D1RenderTarget* rt) noexcept;
  ID2D1Bitmap* decode(ID2D1RenderTarget* rt, const WinImageSource& src);
  /// A second context on `dc`'s device that records shadow shapes into command lists.
  ID2D1DeviceContext* recorder(ID2D1DeviceContext* dc);

  ID2D1RenderTarget* target_ = nullptr;  // the bitmaps' owner
  IWICImagingFactory* wic_ = nullptr;
  bool com_ = false;  // this cache's `CoInitializeEx` succeeded (S_OK / S_FALSE): balanced in `release`
  void* bitmap_cache_ = nullptr;  // owned `NveImageCache*`
  std::unordered_map<uint32_t, Layout> layouts_;
  std::unordered_map<uint32_t, ID2D1SolidColorBrush*> run_brushes_;
  Microsoft::WRL::ComPtr<ID2D1DeviceContext> recorder_;
  Microsoft::WRL::ComPtr<ID2D1SolidColorBrush> recorder_brush_;
  std::unordered_map<uint32_t, NodeShadows> shadows_;
  ID2D1Factory* svg_factory_ = nullptr;  // owner of `svgs_` and `round_stroke_`
  std::unordered_map<uint32_t, SvgGeometry> svgs_;
  Microsoft::WRL::ComPtr<ID2D1StrokeStyle> round_stroke_;
  void bind_factory(ID2D1Factory* factory) noexcept;
};

/// Paints all 8 flat `nve.res.draw_list` opcodes into `bounds` (validated first; clip stack
/// balanced even for corrupt payloads or unbalanced clips). `factory` builds polylines / stroke
/// styles (nullable).
canvas::DrawListDecodeResult render_draw_list_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush,
                                                     ID2D1Factory* factory, const D2D1_RECT_F& bounds,
                                                     std::span<const uint8_t> bytes) noexcept;

/// Paints node `node`'s flat `nve.res.svg_picture` into `bounds` (uniform `xMidYMid meet`,
/// `tint` = CSS `color` of `currentColor` paints) from `cache`'s per-shape `ID2D1PathGeometry` (`SetFillMode` alternate /
/// winding, `AddQuadraticBezier` / `AddBezier`) with `FillGeometry` / round-capped `DrawGeometry`.
/// Malformed or undrawable pictures (or a null `factory`) paint nothing (`false`).
bool render_svg_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory, D2DPaintCache& cache,
                       uint32_t node, const D2D1_RECT_F& bounds, std::span<const uint8_t> bytes,
                       std::optional<uint32_t> tint) noexcept;

/// Paints `tree` (one `BeginDraw` / `EndDraw`) onto any render target: the window's
/// `ID2D1HwndRenderTarget` or an offscreen `ID2D1DCRenderTarget`. `factory` created `rt`; `cache`
/// belongs to `rt`. With `dirty` (DIPs), only that area is cleared and repainted.
HRESULT paint_visual_tree_d2d(ID2D1RenderTarget* rt, ID2D1Factory* factory, const NveWinVisualTree& tree,
                              const DirectWriteTextMeasurer& text, D2DPaintCache& cache,
                              const Rect* dirty = nullptr);

/// Headless: paints `tree` into a 32-bit DIB and writes `out_bmp_path` (no window needed).
bool render_visual_tree_to_bmp(const NveWinVisualTree& tree, const DirectWriteTextMeasurer& text, uint32_t width_px,
                               uint32_t height_px, float scale_factor, std::string_view out_bmp_path,
                               std::string* out_error = nullptr);

/// System cursor (`IDC_*`) of an `NVE_CURSOR_KIND_*`.
[[nodiscard]] LPCWSTR system_cursor(uint8_t kind) noexcept;

/// Per-monitor-DPI-aware top-level window showing one `NveWinHost` surface: Direct2D painting,
/// press / link / wheel / hover / cursor input, native `EDIT` text inputs, queued runtime wakes.
class NveWinHostWindow {
 public:
  explicit NveWinHostWindow(WinHostWindowOptions options = {}, WinWindowHooks hooks = {});
  ~NveWinHostWindow();
  NveWinHostWindow(const NveWinHostWindow&) = delete;
  NveWinHostWindow& operator=(const NveWinHostWindow&) = delete;

  /// Creates the runtime surface and the window (hidden until `show`), sized to its client
  /// area; `error` gets the reason on failure. `host()` is valid only after a successful create.
  bool create(HINSTANCE instance, std::string* error = nullptr);
  void show(int cmd_show = SW_SHOWDEFAULT);
  /// Runs the thread's message loop until `WM_QUIT` (applying optional pre-dispatch `translator`).
  static int run_message_loop(WinMessageTranslator translator = {});
  /// Installs an optional `WNDPROC` message hook for `WM_COMMAND` and custom window messages.
  void set_message_hook(WinMessageHook hook) { message_hook_ = std::move(hook); }
  /// Invoked once right before the HWND detaches / is destroyed (e.g. unbinding desktop menus).
  void set_on_hwnd_teardown(std::function<void(uint32_t)> callback) {
    on_hwnd_teardown_ = std::move(callback);
  }

  /// Renders the current tree to a `.bmp` (client size x DPI scale).
  bool save_screenshot_bmp(std::string_view out_bmp_path, std::string* out_error = nullptr) const;

  void set_title(std::string_view title);
  /// Moves the window to screen `(x, y)` with a client area of `width` x `height` DIPs.
  void set_bounds(int x, int y, int width, int height);
  void focus();
  void close();
  /// Hides the window and drops its Direct2D render target + bitmap caches (`discard_render_target()`).
  void hibernate() noexcept;
  /// `WM_CLOSE`: return `false` to veto.
  void set_on_close_request(std::function<bool(uint32_t)> callback) { on_close_request_ = std::move(callback); }
  void set_on_destroy(std::function<void(uint32_t)> callback) { on_destroy_ = std::move(callback); }
  /// `WM_ACTIVATE(WA_INACTIVE)`: fires when the window loses activation (transient flyout dismiss).
  void set_on_deactivate(std::function<void(uint32_t)> callback) { on_deactivate_ = std::move(callback); }
  /// `WM_SETTINGCHANGE`: UTF-8 setting name (or empty on broadcast).
  void set_on_setting_change(std::function<void(std::string_view)> callback) {
    on_setting_change_ = std::move(callback);
  }
  /// `WM_DPICHANGED`: new per-monitor DPI.
  void set_on_dpi_changed(std::function<void(uint32_t)> callback) { on_dpi_changed_ = std::move(callback); }

  [[nodiscard]] uint32_t surface_id() const noexcept { return options_.surface_id; }
  [[nodiscard]] HWND hwnd() const noexcept { return hwnd_; }
  [[nodiscard]] float dpi_scale() const noexcept;
  [[nodiscard]] NveWinHost& host() noexcept { return *host_; }
  [[nodiscard]] const NveWinHost& host() const noexcept { return *host_; }
  [[nodiscard]] const WinTextInputs& text_inputs() const noexcept { return inputs_; }
  /// Called by the injected `WinA11yProvider` action callback (may run on a COM worker thread).
  void enqueue_a11y_action(WinA11yAction action);

 private:

  static LRESULT CALLBACK static_wnd_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam);
  LRESULT handle_message(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam);

  bool ensure_render_target();
  void discard_render_target() noexcept;
  void on_paint();
  void sync_surface_size(float scale_override = 0.0f);
  void on_wheel(WPARAM wparam, LPARAM lparam, bool horizontal);
  void on_key(WPARAM wparam, LPARAM lparam, bool pressed);
  void sync_native_focus(uint32_t focused_node);
  void on_change();
  void schedule_input_sync();
  void sync_a11y_with_guard(const host::RuntimeSceneGuard& guard);
  void sync_a11y_now();
  void execute_a11y_action(const WinA11yAction& action);
  void drain_a11y_actions();
  void destroy_a11y() noexcept;
  void revoke_drop_target() noexcept;
  void open_link(const std::string& href);
  [[nodiscard]] float effective_dpi_scale() const noexcept;
  [[nodiscard]] float dip(int device_px) const noexcept {
    return static_cast<float>(device_px) / effective_dpi_scale();
  }
  [[nodiscard]] RECT outer_rect(int width_dips, int height_dips) const noexcept;

  WinHostWindowOptions options_;
  WinWindowHooks hooks_;
  std::unique_ptr<NveWinHost> host_;
  WinMessageHook message_hook_;
  std::function<void(uint32_t)> on_hwnd_teardown_;
  WinTextInputs inputs_;
  D2DPaintCache cache_;
  HWND hwnd_ = nullptr;
  std::atomic<HWND> wake_hwnd_{nullptr};  // read by wake posters on any thread; null once destroyed
  /// Cleared on destruction / `WM_DESTROY` so callbacks that destroy `this` stop touching members.
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  std::unique_ptr<WinA11yProvider> a11y_;
  std::mutex a11y_mu_;
  std::vector<WinA11yAction> a11y_actions_;
  ID2D1Factory* d2d_factory_ = nullptr;
  ID2D1HwndRenderTarget* render_target_ = nullptr;
  IDropTarget* drop_target_ = nullptr;
  float active_scale_ = 0.0f;
  bool ole_initialized_ = false;
  bool tracking_leave_ = false;
  bool input_sync_posted_ = false;
  bool in_dpi_change_ = false;
  bool syncing_inputs_inline_ = false;
  std::function<bool(uint32_t)> on_close_request_;
  std::function<void(uint32_t)> on_destroy_;
  std::function<void(uint32_t)> on_deactivate_;
  std::function<void(std::string_view)> on_setting_change_;
  std::function<void(uint32_t)> on_dpi_changed_;
};

}  // namespace nve::win

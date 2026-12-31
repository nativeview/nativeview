// Win32 + Direct2D / DirectWrite host window and the painting API (Windows only).
#pragma once

#if !defined(_WIN32)
#error "NvWinHostWindow.hpp is Windows-only"
#endif

#include <nv/windows/host.hpp>

#include <d2d1_1.h>
#include <windows.h>
#include <wrl/client.h>

#include <atomic>
#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

struct IDropTarget;

namespace nv::win {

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
  virtual void sync_scene(const host::RuntimeSceneGuard& guard, const NvWinVisualTree* visual_tree,
                          uint32_t focused_node_id, float scale_factor,
                          const char* window_title_utf8) noexcept = 0;
  /// Returns `true` iff `(scene_epoch, store_epoch)` stamped on a queued `WinA11yAction` still
  /// matches the live mirrored scene. Checked before each item during batch drain.
  [[nodiscard]] virtual bool is_action_epoch_live(uint32_t scene_epoch,
                                                  uint32_t store_epoch) const noexcept = 0;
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

/// Runtime wake (any thread) -> `NvWinHost::pump()` on the UI thread.
inline constexpr UINT WM_APP_WAKE = WM_APP + 1u;
/// Re-place native child-HWND views after the visual tree changed (coalesced, never inline).
inline constexpr UINT WM_APP_SYNC_NATIVE_VIEWS = WM_APP + 2u;
/// UIA assistive-technology action marshaled from a COM worker thread onto the UI thread.
inline constexpr UINT WM_APP_A11Y_ACTION = WM_APP + 3u;
/// WinRT touch-keyboard (`IInputPane`) occlusion change marshaled onto the UI thread.
inline constexpr UINT WM_APP_KEYBOARD_INSETS = WM_APP + 4u;

/// Type-erased RAII observer guard owned by `NvWinHostWindow` (dropped before `DestroyWindow`).
struct WinOwnedGuard {
  virtual ~WinOwnedGuard() = default;
};

struct WinKeyboardInsetEvent {
  float height = 0.0f;
  uint16_t animation_duration_ms = 0u;
  uint16_t flags = 0u;
};

struct WinKeyboardDeliveryState {
  std::mutex mu;
  HWND wake_hwnd = nullptr;
  WinKeyboardInsetEvent pending{};
  bool has_pending = false;
  bool revoked = false;
};

struct WinHostWindowOptions {
  std::string title{"NV Windows Host Shell"};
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
  std::function<std::unique_ptr<WinOwnedGuard>(HWND hwnd, std::function<void(WinKeyboardInsetEvent)> on_insets)>
      attach_input_pane;
};

/// Device resources of ONE render target, owned next to it (window member, screenshot local) and
/// released deterministically with it: per-node DirectWrite layouts, solid brushes, and Direct2D
/// box-shadow effect graphs. UI-thread only.
class D2DPaintCache {
 public:
  D2DPaintCache() = default;
  ~D2DPaintCache() { release(); }
  D2DPaintCache(const D2DPaintCache&) = delete;
  D2DPaintCache& operator=(const D2DPaintCache&) = delete;

  /// Layout of node `node`'s `text` in a `width` x `height` box. Borrowed until the next call
  /// for the node or `prune`.
  IDWriteTextLayout* layout(const DirectWriteTextMeasurer& m, uint32_t node, std::string_view text,
                            const TextPaint& style, float width, float height,
                            std::span<const WinTextRun> runs = {});
  /// Cached solid color brush owned by `rt` for `rgba` scaled by `alpha` (reused across repaints;
  /// evicted cleanly on target change or `release()`).
  ID2D1SolidColorBrush* solid_brush(ID2D1RenderTarget* rt, uint32_t rgba, float alpha = 1.0f);
  /// Paints node `n`'s outer box shadows around its border box (or its `inset` ones into its
  /// padding box), along its `border_shape` or rounded by `radius`, on `dc`, `rt`'s device
  /// context, through Direct2D effects (`D2DShadow.cpp`).
  void paint_shadows(ID2D1RenderTarget* rt, ID2D1DeviceContext* dc, const WinNodeVisual& n, const Rect& border_box,
                     float radius, bool inset);
  /// A context on `dc`'s device recording into a fresh command list (`BeginDraw` called, identity
  /// transform), one per nesting `depth`: a content filter's subtree, a backdrop filter's scene
  /// below the node. Null when unavailable. End it with `end_recording(depth)`.
  ID2D1DeviceContext* begin_recording(ID2D1DeviceContext* dc, uint32_t depth);
  /// Ends `begin_recording(depth)`: the closed command list (null on failure).
  Microsoft::WRL::ComPtr<ID2D1CommandList> end_recording(uint32_t depth);
  /// Node `node`'s cached `filter` (or `backdrop` filter) effect graph for `stages`, fed `input`
  /// (cropped to `crop` first when given: a backdrop samples only the node's box) and drawable on
  /// `dc`. Direct2D evaluates a drawn graph only when the frame (or a recording holding it) plays
  /// back, so each use within a frame gets its own graph, and inputs stay set until `end_frame`;
  /// graphs are reused across frames per drawing context. Borrowed; null when unavailable.
  ID2D1Image* filter_output(ID2D1DeviceContext* dc, uint32_t node, bool backdrop,
                            std::span<const host::FilterStage> stages, ID2D1Image* input, const Rect* crop);
  /// Composites a recorded command list through `CLSID_D2D13DTransform` using the 4x4 matrix `mat`.
  void draw_3d_transform(ID2D1DeviceContext* dc, ID2D1CommandList* list, const host::Mat4& mat);
  /// Cached factory-owned stroke style for dotted (`dotted=true`) or dashed text decorations.
  ID2D1StrokeStyle* decoration_stroke(ID2D1Factory* factory, bool dotted) noexcept;
  /// Cached factory-owned stroke style for `BorderStyle` (`Dashed`, `Dotted`, or `Solid`+round).
  ID2D1StrokeStyle* border_stroke(ID2D1Factory* factory, uint8_t style, bool round_join = false) noexcept;
  /// Cached factory-owned stroke style for `BorderStyle` + optional custom `DashPattern`.
  ID2D1StrokeStyle* border_stroke(ID2D1Factory* factory, uint8_t style, float stroke_width, float perimeter,
                                  bool has_dash, const host::DashPattern& dash, bool round_join = false,
                                  float render_stroke_width = -1.0f) noexcept;
  /// Cached unit-radius conic wedge path geometry (`opaque=true` adds +0.004 rad seam overlap).
  ID2D1PathGeometry* conic_wedge(ID2D1Factory* factory, bool opaque) noexcept;
  /// Bounded 32-entry LRU lookup/insert for decoded `Visual::mask_image` `ID2D1Bitmap`s on `rt`.
  ID2D1Bitmap* cached_mask_bitmap(ID2D1RenderTarget* rt, std::string_view uri, bool& hit) noexcept;
  void store_mask_bitmap(ID2D1RenderTarget* rt, std::string_view uri, ID2D1Bitmap* bmp);
  /// After the frame's `EndDraw`: unhooks the recordings from the filter graphs (so the cache does
  /// not keep them alive) and starts the next frame's graph uses.
  void end_frame() noexcept;
  /// Drops layouts, shadows and filter graphs of nodes `tree` no longer has.
  void prune(const NvWinVisualTree& tree);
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
    float border_width = 0.0f;
    bool continuous = false;  // squircle corners (`NV_CORNER_CURVE_CONTINUOUS`)
    std::vector<host::BoxShadow> shadows;
    std::vector<uint8_t> shape;  // `border_shape` bytes the graphs follow (empty: rounded rect)
    std::vector<Microsoft::WRL::ComPtr<ID2D1Effect>> effects;  // in `shadows` order (painted reversed)
  };
  struct NodeShadows {
    ShadowGraphs outer;  // around the border box
    ShadowGraphs inset;  // into the padding box
  };
  /// One node's `filter` or `backdrop_filter` effect chain, built for `stages` on `owner`.
  struct FilterGraph {
    std::vector<host::FilterStage> stages;
    ID2D1DeviceContext* owner = nullptr;  // context the effects were created on (draws them)
    std::vector<Microsoft::WRL::ComPtr<ID2D1Effect>> effects;
    std::vector<std::pair<ID2D1Effect*, UINT32>> inputs;  // effect inputs fed the chain's source
    ID2D1Effect* crop = nullptr;                          // backdrops: the first effect
    Microsoft::WRL::ComPtr<ID2D1Image> output;
  };
  /// A node's graphs of one kind; the first `used` were drawn this frame.
  struct FilterUses {
    std::vector<FilterGraph> graphs;
    size_t used = 0u;
  };
  struct NodeFilters {
    FilterUses content;
    FilterUses backdrop;
  };
  void bind_target(ID2D1RenderTarget* rt) noexcept;
  /// A second context on `dc`'s device that records shadow shapes into command lists.
  ID2D1DeviceContext* recorder(ID2D1DeviceContext* dc);

  ID2D1RenderTarget* target_ = nullptr;  // target owning brushes and shadow effects
  std::unordered_map<uint32_t, Layout> layouts_;
  std::unordered_map<uint32_t, ID2D1SolidColorBrush*> run_brushes_;
  Microsoft::WRL::ComPtr<ID2D1DeviceContext> recorder_;
  Microsoft::WRL::ComPtr<ID2D1SolidColorBrush> recorder_brush_;
  std::unordered_map<uint32_t, NodeShadows> shadows_;
  std::unordered_map<uint32_t, NodeFilters> filters_;
  std::vector<Microsoft::WRL::ComPtr<ID2D1DeviceContext>> recorders_;  // per recording depth
  std::vector<Microsoft::WRL::ComPtr<ID2D1CommandList>> recording_;    // open list per depth
  Microsoft::WRL::ComPtr<ID2D1StrokeStyle> dot_stroke_;
  Microsoft::WRL::ComPtr<ID2D1StrokeStyle> dash_stroke_;
  Microsoft::WRL::ComPtr<ID2D1StrokeStyle> border_strokes_[6];  // [round_join ? 3 : 0] + {solid_round, dashed, dotted}
  struct CustomStrokeKey {
    uint32_t on_bits = 0u;
    uint32_t off_bits = 0u;
    uint8_t cap = 0u;
    bool round_join = false;
    friend bool operator==(const CustomStrokeKey&, const CustomStrokeKey&) noexcept = default;
  };
  struct CustomStrokeEntry {
    CustomStrokeKey key;
    Microsoft::WRL::ComPtr<ID2D1StrokeStyle> stroke;
  };
  std::vector<CustomStrokeEntry> custom_strokes_;
  struct MaskBitmapEntry {
    std::string uri;
    Microsoft::WRL::ComPtr<ID2D1Bitmap> bitmap;
  };
  std::vector<MaskBitmapEntry> mask_bitmaps_;
  Microsoft::WRL::ComPtr<ID2D1PathGeometry> conic_wedge_opaque_;
  Microsoft::WRL::ComPtr<ID2D1PathGeometry> conic_wedge_alpha_;
};

/// Paints `tree` (one `BeginDraw` / `EndDraw`) onto any render target: the window's
/// `ID2D1HwndRenderTarget` or an offscreen `ID2D1DCRenderTarget`. `factory` created `rt`; `cache`
/// belongs to `rt`. With `dirty` (DIPs), only that area is cleared and repainted.
HRESULT paint_visual_tree_d2d(ID2D1RenderTarget* rt, ID2D1Factory* factory, const NvWinVisualTree& tree,
                              const DirectWriteTextMeasurer& text, D2DPaintCache& cache,
                              const Rect* dirty = nullptr, bool offscreen = false);

/// Headless: paints `tree` into a 32-bit DIB and writes `out_bmp_path` (no window needed).
bool render_visual_tree_to_bmp(NvWinVisualTree& tree, const DirectWriteTextMeasurer& text, uint32_t width_px,
                               uint32_t height_px, float scale_factor, std::string_view out_bmp_path,
                               std::string* out_error = nullptr);

/// Headless: paints `tree` into a 32-bit DIB and writes `out_png_path` via WIC (no window needed).
bool render_visual_tree_to_png(NvWinVisualTree& tree, const DirectWriteTextMeasurer& text, uint32_t width_px,
                               uint32_t height_px, float scale_factor, std::string_view out_png_path,
                               std::string* out_error = nullptr);

/// System cursor (`IDC_*`) of an `NV_CURSOR_KIND_*`.
[[nodiscard]] LPCWSTR system_cursor(uint8_t kind) noexcept;

/// Per-monitor-DPI-aware top-level window showing one `NvWinHost` surface: Direct2D painting,
/// press / link / wheel / hover / cursor input, native component child views, queued runtime wakes.
class NvWinHostWindow {
 public:
  explicit NvWinHostWindow(WinHostWindowOptions options = {}, WinWindowHooks hooks = {});
  ~NvWinHostWindow();
  NvWinHostWindow(const NvWinHostWindow&) = delete;
  NvWinHostWindow& operator=(const NvWinHostWindow&) = delete;

  /// Creates the runtime surface and the window (hidden until `show`), sized to its client
  /// area; `error` gets the reason on failure. `host()` is valid only after a successful create.
  bool create(HINSTANCE instance, std::string* error = nullptr);
  void show(int cmd_show = SW_SHOWDEFAULT);
  /// Runs the thread's message loop until `WM_QUIT` (applying optional pre-dispatch `translator`).
  static int run_message_loop(WinMessageTranslator translator = {});
  /// Installs an optional `WNDPROC` message hook for `WM_COMMAND` and custom window messages.
  void set_message_hook(WinMessageHook hook) { message_hook_ = std::move(hook); }
  /// Invoked when the HWND is ready (immediately if already created, or during `create()`).
  void set_on_hwnd_ready(std::function<void(uint32_t, HWND)> callback) {
    on_hwnd_ready_ = std::move(callback);
    if (hwnd_ != nullptr && on_hwnd_ready_) on_hwnd_ready_(options_.surface_id, hwnd_);
  }
  /// Invoked once right before the HWND detaches / is destroyed (or replaced while live).
  void set_on_hwnd_teardown(std::function<void(uint32_t)> callback) {
    if (auto prev = std::exchange(on_hwnd_teardown_, std::move(callback)); prev && hwnd_ != nullptr) {
      prev(options_.surface_id);
    }
  }

  /// Renders the current tree to a `.bmp` (client size x DPI scale).
  bool save_screenshot_bmp(std::string_view out_bmp_path, std::string* out_error = nullptr);

  void set_title(std::string_view title);
  /// Moves the window to screen `(x, y)` with a client area of `width` x `height` DIPs.
  void set_bounds(int x, int y, int width, int height);
  void focus();
  void close();
  /// Hides the window and drops its Direct2D render target + bitmap caches (`discard_render_target()`).
  void hibernate() noexcept;
  /// Broadcasts OS memory pressure (`NV_MEMORY_PRESSURE_*`) to the runtime hub, plugins, and D2D cache.
  void notify_memory_pressure(NvMemoryPressureLevel level) noexcept;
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
  [[nodiscard]] NvWinHost& host() noexcept { return *host_; }
  [[nodiscard]] const NvWinHost& host() const noexcept { return *host_; }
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
  // Pointer input (HostWindowPointer.cpp): raw samples to the core pointer stage.
  LRESULT on_mouse(UINT msg, WPARAM wparam, LPARAM lparam);
  /// `WM_POINTER*` of a touch / pen contact; `false` for the mouse (handled as `WM_MOUSE*`).
  bool on_pointer(UINT msg, WPARAM wparam);
  /// Window deactivation: every pointer ends (W3C `pointercancel`).
  void cancel_pointers();
  /// Unexpected Win32 mouse capture loss (`WM_CAPTURECHANGED`): cancels only the mouse pointer.
  void cancel_mouse_pointer();
  /// Lets the host have a sample. The OS focus follows the press, so that keys go to what people see focused.
  uint32_t dispatch_pointer(NvInteractionEvent kind, float x, float y, uint32_t pointer_id, uint8_t pointer_type,
                            uint8_t button, uint16_t buttons, const NvPointerExt* ext, uint64_t ts_us);
  void handle_selection_pointer(NvInteractionEvent kind, float x, float y, uint64_t ts_us, bool is_touch);
  bool handle_selection_key(std::string_view key, uint32_t flags);
  bool handle_paste_clipboard(uint32_t flags);
  void sync_selection_visuals();
  /// The live OS drag slop and double-click time for the core gesture arena.
  void report_gesture_settings();
  void on_key(WPARAM wparam, LPARAM lparam, bool pressed);
  static void on_native_tab(void* user, bool reverse);
  static bool on_native_focus(void* user, uint32_t node_id);
  void sync_native_focus(uint32_t focused_node);
  void on_change();
  void sync_live_paint_timer() noexcept;
  void sync_tick_timer() noexcept;
  void kill_tick_timer() noexcept;
  void kill_scroll_snap_timer() noexcept;
  void kill_wheel_pinch_timer() noexcept;
  void schedule_native_sync();
  void sync_a11y_with_guard(const host::RuntimeSceneGuard& guard);
  void sync_a11y_now();
  void execute_a11y_action(const WinA11yAction& action);
  void drain_a11y_actions();
  void destroy_a11y() noexcept;
  void revoke_drop_target() noexcept;
  [[nodiscard]] float effective_dpi_scale() const noexcept;
  [[nodiscard]] float dip(int device_px) const noexcept {
    return static_cast<float>(device_px) / effective_dpi_scale();
  }
  [[nodiscard]] RECT outer_rect(int width_dips, int height_dips) const noexcept;

  WinHostWindowOptions options_;
  WinWindowHooks hooks_;
  std::unique_ptr<NvWinHost> host_;
  WinMessageHook message_hook_;
  std::function<void(uint32_t, HWND)> on_hwnd_ready_;
  std::function<void(uint32_t)> on_hwnd_teardown_;
  D2DPaintCache cache_;
  HWND hwnd_ = nullptr;
  std::atomic<HWND> wake_hwnd_{nullptr};  // read by wake posters on any thread; null once destroyed
  /// Cleared on destruction / `WM_DESTROY` so callbacks that destroy `this` stop touching members.
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  std::unique_ptr<WinA11yProvider> a11y_;
  std::unique_ptr<WinOwnedGuard> input_pane_guard_;
  std::shared_ptr<WinKeyboardDeliveryState> keyboard_delivery_ = std::make_shared<WinKeyboardDeliveryState>();
  std::mutex a11y_mu_;
  std::vector<WinA11yAction> a11y_actions_;
  ID2D1Factory* d2d_factory_ = nullptr;
  ID2D1HwndRenderTarget* render_target_ = nullptr;
  IDropTarget* drop_target_ = nullptr;
  float active_scale_ = 0.0f;
  bool ole_initialized_ = false;
  bool tracking_leave_ = false;
  bool releasing_capture_ = false;
  bool native_sync_posted_ = false;
  bool in_dpi_change_ = false;
  bool syncing_native_inline_ = false;
  UINT live_paint_interval_ms_ = 0u;
  bool tick_timer_active_ = false;
  bool scroll_snap_timer_active_ = false;
  bool wheel_pinch_timer_active_ = false;
  static constexpr UINT_PTR kLivePaintTimerId = 1u;
  static constexpr UINT_PTR kTickTimerId = 2u;
  static constexpr UINT_PTR kScrollSnapTimerId = 3u;
  /// Ends a Ctrl+wheel pinch burst after this long without another step.
  static constexpr UINT_PTR kWheelPinchTimerId = 4u;
  static constexpr UINT kWheelPinchIdleMs = 150u;
  std::function<bool(uint32_t)> on_close_request_;
  std::function<void(uint32_t)> on_destroy_;
  std::function<void(uint32_t)> on_deactivate_;
  std::function<void(std::string_view)> on_setting_change_;
  std::function<void(uint32_t)> on_dpi_changed_;
  host::CanvasTextSelection selection_;
  std::vector<host::SelectableTextNode> selection_nodes_;
};

}  // namespace nv::win

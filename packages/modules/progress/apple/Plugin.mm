#import <nv/progress/apple/plugin.h>

#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>

#include <nv/host/bound_table.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/progress/nv_progress_tables.generated.h>
#include <nv/progress/paint_state.hpp>

#include <atomic>
#include <cmath>
#include <cstdint>
#include <ctime>
#include <memory>
#include <optional>
#include <unordered_map>

#if TARGET_OS_OSX
/// Native `NSProgressIndicator` subclass pausing indeterminate animations whenever hidden or off-window.
@interface NvMacProgressIndicator : NSProgressIndicator
@property (nonatomic, assign) BOOL nvShouldAnimate;
@property (nonatomic, assign, readonly) BOOL nvAnimating;
@end

@implementation NvMacProgressIndicator

- (void)setNvShouldAnimate:(BOOL)nvShouldAnimate {
  if (_nvShouldAnimate == nvShouldAnimate) return;
  _nvShouldAnimate = nvShouldAnimate;
  [self _syncAnimation];
}

- (void)setHidden:(BOOL)hidden {
  [super setHidden:hidden];
  [self _syncAnimation];
}

- (void)viewDidHide {
  [super viewDidHide];
  [self _syncAnimation];
}

- (void)viewDidUnhide {
  [super viewDidUnhide];
  [self _syncAnimation];
}

- (void)viewDidMoveToWindow {
  [super viewDidMoveToWindow];
  [self _syncAnimation];
}

- (void)layout {
  [super layout];
  if (self.indeterminate) {
    const CGSize sz = self.bounds.size;
    const NSProgressIndicatorStyle target_style =
        (sz.width > 0.0 && sz.height > 0.0 && sz.width <= sz.height * 1.5 && sz.height >= 16.0)
            ? NSProgressIndicatorStyleSpinning
            : NSProgressIndicatorStyleBar;
    if (self.style != target_style) {
      const BOOL was_animating = _nvAnimating;
      if (was_animating) {
        [self stopAnimation:nil];
        _nvAnimating = NO;
      }
      self.style = target_style;
      [self _syncAnimation];
    }
  }
}

- (void)_syncAnimation {
  const BOOL want = _nvShouldAnimate && self.indeterminate && !self.isHiddenOrHasHiddenAncestor && self.window != nil;
  if (want && !_nvAnimating) {
    [self startAnimation:nil];
    _nvAnimating = YES;
  } else if (!want && _nvAnimating) {
    [self stopAnimation:nil];
    _nvAnimating = NO;
  }
}

@end
#else
/// Native `UIActivityIndicatorView` subclass pausing animation whenever hidden or off-window.
@interface NvIosActivityIndicator : UIActivityIndicatorView
@property (nonatomic, assign) BOOL nvShouldAnimate;
@end

@implementation NvIosActivityIndicator

- (void)setNvShouldAnimate:(BOOL)nvShouldAnimate {
  if (_nvShouldAnimate == nvShouldAnimate) return;
  _nvShouldAnimate = nvShouldAnimate;
  [self _syncAnimation];
}

- (void)setHidden:(BOOL)hidden {
  [super setHidden:hidden];
  [self _syncAnimation];
}

- (void)didMoveToWindow {
  [super didMoveToWindow];
  [self _syncAnimation];
}

- (void)_syncAnimation {
  const BOOL want = _nvShouldAnimate && !self.hidden && self.window != nil;
  if (want) {
    if (!self.isAnimating) [self startAnimating];
  } else {
    if (self.isAnimating) [self stopAnimating];
  }
}

@end
#endif

namespace nv::progress::apple {

namespace {

void apply_progress_accessibility(NvPlatformView *view,
                                  const nv::apple::NodeSemantics *sem,
                                  std::optional<float> fraction) {
  if (view == nil) return;
  const bool hidden = sem != nullptr && sem->hidden;
  const bool explicit_role = sem != nullptr && sem->explicit_role;
  const bool explicit_value = sem != nullptr && sem->has_explicit_value;
  const bool has_value_now = sem != nullptr && sem->value_now.has_value();
  const bool default_role = sem == nullptr || sem->role == nv::apple::A11yRole::Group ||
                            sem->role == nv::apple::A11yRole::ProgressBar;
#if TARGET_OS_OSX
  if (!hidden && !explicit_role && default_role) {
    view.accessibilityElement = YES;
    view.accessibilityRole = NSAccessibilityProgressIndicatorRole;
  }
  if (!explicit_value && !has_value_now) {
    if (fraction.has_value()) {
      view.accessibilityMinValue = @(0.0);
      view.accessibilityMaxValue = @(1.0);
      view.accessibilityValue = @(static_cast<double>(*fraction));
    } else {
      view.accessibilityMinValue = nil;
      view.accessibilityMaxValue = nil;
      view.accessibilityValue = nil;
    }
  }
#else
  if (!hidden && !explicit_role && default_role) {
    view.isAccessibilityElement = YES;
  }
  if (!explicit_value && !has_value_now) {
    if (fraction.has_value()) {
      const int pct = static_cast<int>(std::lround(static_cast<double>(*fraction) * 100.0));
      view.accessibilityValue = [NSString stringWithFormat:@"%d%%", pct];
    } else {
      view.accessibilityValue = nil;
    }
  }
#endif
}

struct TimerNode {
  __weak NvPlatformView *view = nil;
  nv::progress::ProgressEntry entry{};
  bool update_default_a11y_value = true;
};

class ProgressViewComponent final : public nv::apple::NativeViewComponent {
 public:
  explicit ProgressViewComponent(std::optional<int64_t> fixed_now_s) noexcept : fixed_now_s_(fixed_now_s) {
    ticker_.set_invalidate(^(uint32_t nid) {
      this->tick_timer_node(nid);
    });
  }

  uint64_t table_key() const noexcept override { return NV_TABLE_PROGRESS_KEY; }
  bool needs_view_data() const noexcept override { return true; }
  bool invalidates_on_children() const noexcept override { return true; }
  bool has_leaf_measurer() const noexcept override { return true; }
  bool measure_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) const noexcept override {
    return measure_leaf_impl(input, out_w, out_h);
  }
  static bool measure_leaf_impl(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
    if (nv::host::leaf_has_visual_children(input)) return false;
#if !TARGET_OS_OSX
    if (nv::host::leaf_row_bits(input, NV_TABLE_PROGRESS_INDETERMINATE) != 0u) {
      static std::atomic<bool> spinner_probed{false};
      static CGSize spinner_cached = CGSizeZero;
      CGSize spinner_size{};
      if (spinner_probed.load(std::memory_order_acquire)) {
        spinner_size = spinner_cached;
      } else if ([NSThread isMainThread]) {
        @autoreleasepool {
          UIActivityIndicatorView *probe =
              [[UIActivityIndicatorView alloc] initWithActivityIndicatorStyle:UIActivityIndicatorViewStyleMedium];
          const CGSize sz = [probe sizeThatFits:CGSizeZero];
          spinner_cached = CGSizeMake(sz.width > 0.0 ? std::ceil(sz.width) : 20.0,
                                      sz.height > 0.0 ? std::ceil(sz.height) : 20.0);
        }
        spinner_probed.store(true, std::memory_order_release);
        spinner_size = spinner_cached;
      } else {
        spinner_size = CGSizeMake(20.0, 20.0);
      }
      return nv::host::leaf_measure_fixed_box(input, static_cast<float>(spinner_size.width),
                                              static_cast<float>(spinner_size.height), out_w, out_h);
    }
#endif
    static std::atomic<bool> bar_probed{false};
    static float bar_cached_h = 0.0f;
    float bar_h = 0.0f;
    if (bar_probed.load(std::memory_order_acquire)) {
      bar_h = bar_cached_h;
    } else if ([NSThread isMainThread]) {
      @autoreleasepool {
#if TARGET_OS_OSX
        NSProgressIndicator *probe = [[NSProgressIndicator alloc] initWithFrame:NSZeroRect];
        probe.style = NSProgressIndicatorStyleBar;
        const CGFloat h = probe.fittingSize.height;
        bar_cached_h = h > 0.0 ? static_cast<float>(h) : 16.0f;
#else
        UIProgressView *probe = [[UIProgressView alloc] initWithProgressViewStyle:UIProgressViewStyleDefault];
        const CGFloat h = [probe sizeThatFits:CGSizeMake(nv::progress::kDefaultWidthPx, 0.0)].height;
        bar_cached_h = h > 0.0 ? static_cast<float>(std::ceil(h)) : 4.0f;
#endif
      }
      bar_probed.store(true, std::memory_order_release);
      bar_h = bar_cached_h;
    } else {
#if TARGET_OS_OSX
      bar_h = 16.0f;
#else
      bar_h = 4.0f;
#endif
    }
    return nv::host::leaf_measure_clamped_box(input, nv::progress::kDefaultWidthPx, bar_h, 0.0f, out_w, out_h);
  }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    scene_ = &scene;
    table_.bind(scene, NV_TABLE_PROGRESS_DESC);
  }

  uint8_t subtag(uint32_t node_index) const noexcept override {
    if (scene_ != nullptr && nv::host::has_visual_children(*scene_, node_index)) return 2u;
    const nv::host::RowRef row = table_.at(node_index);
    return (row.present() && row.boolean(NV_TABLE_PROGRESS_INDETERMINATE)) ? 1u : 0u;
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    const uint8_t tag = subtag(ctx.node_index);
    if (tag == 2u) {
      NvAppleContainerView *container = [[NvAppleContainerView alloc] initWithFrame:CGRectZero];
      container.nvNodeId = ctx.node_id;
      container.nvFocusHost = ctx.host;
#if TARGET_OS_OSX
      container.wantsLayer = YES;
#else
      container.tag = static_cast<NSInteger>(ctx.node_id);
      container.userInteractionEnabled = YES;
#endif
      return container;
    }

#if TARGET_OS_OSX
    NvMacProgressIndicator *indicator = [[NvMacProgressIndicator alloc] initWithFrame:NSZeroRect];
    indicator.style = NSProgressIndicatorStyleBar;
    indicator.indeterminate = (tag == 1u) ? YES : NO;
    indicator.minValue = 0.0;
    indicator.maxValue = 1.0;
    indicator.displayedWhenStopped = YES;
    indicator.usesThreadedAnimation = NO;
    indicator.wantsLayer = YES;
    return indicator;
#else
    if (tag == 1u) {
      NvIosActivityIndicator *spinner =
          [[NvIosActivityIndicator alloc] initWithActivityIndicatorStyle:UIActivityIndicatorViewStyleMedium];
      spinner.frame = CGRectZero;
      spinner.tag = static_cast<NSInteger>(ctx.node_id);
      spinner.hidesWhenStopped = NO;
      return spinner;
    }
    UIProgressView *bar = [[UIProgressView alloc] initWithProgressViewStyle:UIProgressViewStyleDefault];
    bar.frame = CGRectZero;
    bar.tag = static_cast<NSInteger>(ctx.node_id);
    return bar;
#endif
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (ctx.scene == nullptr) return;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    nv::progress::ProgressEntry entry{};
    entry.value = row.f32(NV_TABLE_PROGRESS_VALUE);
    entry.total = row.f32(NV_TABLE_PROGRESS_TOTAL);
    entry.indeterminate = row.boolean(NV_TABLE_PROGRESS_INDETERMINATE);
    entry.counts_down = row.boolean(NV_TABLE_PROGRESS_COUNTS_DOWN);
    entry.timer_start_s = row.i64(NV_TABLE_PROGRESS_TIMER_START_S);
    entry.timer_end_s = row.i64(NV_TABLE_PROGRESS_TIMER_END_S);
    if (const auto c = row.opt_color(NV_TABLE_PROGRESS_TINT)) entry.tint = nv::host::Rgba{c->packed};

    const int64_t now_s = fixed_now_s_.value_or(static_cast<int64_t>(std::time(nullptr)));
    const std::optional<float> fraction = nv::progress::compute_fraction(entry, now_s);
#if !TARGET_OS_OSX
    const nv::apple::NodeStyle *style = ctx.view_data != nullptr ? &ctx.view_data->style : nullptr;
#endif
    const nv::apple::NodeSemantics *sem = ctx.view_data != nullptr ? &ctx.view_data->semantics : nullptr;

    if ([view isKindOfClass:[NvAppleContainerView class]]) {
      stop_timer_for(ctx.node_id);
      NvAppleContainerView *container = (NvAppleContainerView *)view;
      container.nvNodeId = ctx.node_id;
      container.nvFocusHost = ctx.host;
#if !TARGET_OS_OSX
      container.tag = static_cast<NSInteger>(ctx.node_id);
#endif
      apply_progress_accessibility(container, sem, fraction);
      return;
    }

#if TARGET_OS_OSX
    if ([view isKindOfClass:[NvMacProgressIndicator class]]) {
      NvMacProgressIndicator *indicator = (NvMacProgressIndicator *)view;
      if (entry.indeterminate) {
        stop_timer_for(ctx.node_id);
        indicator.indeterminate = YES;
        indicator.nvShouldAnimate = YES;
      } else {
        indicator.nvShouldAnimate = NO;
        indicator.indeterminate = NO;
        indicator.style = NSProgressIndicatorStyleBar;
        indicator.minValue = 0.0;
        indicator.maxValue = 1.0;
        indicator.displayedWhenStopped = YES;
        indicator.doubleValue = static_cast<double>(fraction.value_or(0.0f));
        sync_timer_for(ctx.node_id, indicator, entry, sem, now_s);
      }
      apply_progress_accessibility(indicator, sem, fraction);
    }
#else
    if ([view isKindOfClass:[NvIosActivityIndicator class]]) {
      stop_timer_for(ctx.node_id);
      NvIosActivityIndicator *spinner = (NvIosActivityIndicator *)view;
      spinner.tag = static_cast<NSInteger>(ctx.node_id);
      spinner.color = entry.tint.has_value() ? nv::apple::color_from_rgba(entry.tint->packed) : nil;
      spinner.nvShouldAnimate = YES;
      apply_progress_accessibility(spinner, sem, std::nullopt);
    } else if ([view isKindOfClass:[UIProgressView class]]) {
      UIProgressView *bar = (UIProgressView *)view;
      bar.tag = static_cast<NSInteger>(ctx.node_id);
      [bar setProgress:fraction.value_or(0.0f) animated:NO];
      bar.progressTintColor = entry.tint.has_value() ? nv::apple::color_from_rgba(entry.tint->packed) : nil;
      if (style != nullptr && ((style->background_rgba >> 24u) & 0xFFu) > 0u) {
        bar.trackTintColor = nv::apple::color_from_rgba(style->background_rgba);
        bar.layer.backgroundColor = nil;
      } else {
        bar.trackTintColor = nil;
      }
      sync_timer_for(ctx.node_id, bar, entry, sem, now_s);
      apply_progress_accessibility(bar, sem, fraction);
    }
#endif
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    stop_timer_for(node_id);
#if TARGET_OS_OSX
    if ([view isKindOfClass:[NvMacProgressIndicator class]]) {
      ((NvMacProgressIndicator *)view).nvShouldAnimate = NO;
    } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
      ((NvAppleContainerView *)view).nvFocusHost = nil;
    }
#else
    if ([view isKindOfClass:[NvIosActivityIndicator class]]) {
      ((NvIosActivityIndicator *)view).nvShouldAnimate = NO;
    } else if ([view isKindOfClass:[NvAppleContainerView class]]) {
      ((NvAppleContainerView *)view).nvFocusHost = nil;
    }
#endif
  }

  void clear() noexcept override {
    timer_nodes_.clear();
    ticker_.clear();
    scene_ = nullptr;
  }

 private:
  void stop_timer_for(uint32_t node_id) {
    if (timer_nodes_.erase(node_id) > 0u) {
      ticker_.erase(node_id);
      ticker_.sync(!fixed_now_s_.has_value());
    }
  }

  void sync_timer_for(uint32_t node_id,
                      NvPlatformView *view,
                      const nv::progress::ProgressEntry &entry,
                      const nv::apple::NodeSemantics *sem,
                      int64_t now_s) {
    if (entry.has_timer_interval() && now_s < entry.timer_end_s) {
      const bool allow_a11y = sem == nullptr || (!sem->has_explicit_value && !sem->value_now.has_value());
      timer_nodes_[node_id] = TimerNode{view, entry, allow_a11y};
      ticker_.set_live(node_id, true);
    } else {
      timer_nodes_.erase(node_id);
      ticker_.erase(node_id);
    }
    ticker_.sync(!fixed_now_s_.has_value());
  }

  void tick_timer_node(uint32_t node_id) {
    const auto it = timer_nodes_.find(node_id);
    if (it == timer_nodes_.end()) return;
    NvPlatformView *view = it->second.view;
    if (view == nil) {
      stop_timer_for(node_id);
      return;
    }
#if TARGET_OS_OSX
    if (view.isHiddenOrHasHiddenAncestor || view.window == nil) return;
#else
    if (view.window == nil) return;
    for (UIView *v = view; v != nil; v = v.superview) {
      if (v.hidden) return;
    }
#endif
    const nv::progress::ProgressEntry entry = it->second.entry;
    const bool update_a11y = it->second.update_default_a11y_value;
    const int64_t now_s = fixed_now_s_.value_or(static_cast<int64_t>(std::time(nullptr)));
    const std::optional<float> fraction = nv::progress::compute_fraction(entry, now_s);
    if (!fraction.has_value()) {
      stop_timer_for(node_id);
      return;
    }
#if TARGET_OS_OSX
    if ([view isKindOfClass:[NvMacProgressIndicator class]]) {
      NvMacProgressIndicator *indicator = (NvMacProgressIndicator *)view;
      if (!indicator.indeterminate) {
        indicator.doubleValue = static_cast<double>(*fraction);
        if (update_a11y) {
          indicator.accessibilityValue = @(static_cast<double>(*fraction));
        }
      }
    }
#else
    if ([view isKindOfClass:[UIProgressView class]]) {
      UIProgressView *bar = (UIProgressView *)view;
      [bar setProgress:*fraction animated:NO];
      if (update_a11y) {
        const int pct = static_cast<int>(std::lround(static_cast<double>(*fraction) * 100.0));
        bar.accessibilityValue = [NSString stringWithFormat:@"%d%%", pct];
      }
    }
#endif
    if (now_s >= entry.timer_end_s) {
      stop_timer_for(node_id);
    }
  }

  std::optional<int64_t> fixed_now_s_;
  const nv::host::SceneReader *scene_ = nullptr;
  nv::host::BoundTable table_;
  std::unordered_map<uint32_t, TimerNode> timer_nodes_;
  nv::apple::LiveNodeTicker ticker_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_progress_view_component(
    std::optional<int64_t> fixed_now_s) {
  return std::make_shared<ProgressViewComponent>(fixed_now_s);
}

bool measure_progress_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept {
  return ProgressViewComponent::measure_leaf_impl(input, out_w, out_h);
}

}  // namespace nv::progress::apple

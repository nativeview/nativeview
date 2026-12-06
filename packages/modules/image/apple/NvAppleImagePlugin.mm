#import <nv/image/apple/plugin.h>
#import <nv/apple/component_host.h>
#import <nv/apple/node_press.h>

#include <nv/host/bound_table.hpp>
#include <nv/image/source.hpp>
#include <nv/image/nv_image_tables.generated.h>
#include <nv/media_fit/placement.hpp>

static_assert(nv::image::kMaxImageUrlBytes == NV_MAX_IMAGE_URL_BYTES,
              "nv::image::kMaxImageUrlBytes must match generated IMAGE_CACHE_POLICY");

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <memory>
#include <span>
#include <string>
#include <unordered_map>

@interface NvAppleImageView ()
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvHost;
@property (nonatomic, assign) uint32_t nvNodeId, nvFit, nvSampling;
@property (nonatomic, assign) float nvBorderRadius;
@property (nonatomic, copy, nullable) void (^nvOnGeometryChange)(NvAppleImageView *view);
@end

@implementation NvAppleImageView {
  CGSize _nvLastSize;
  CGFloat _nvLastScale;
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    _nvFit = NV_IMAGE_FIT_COVER;
    _nvSampling = NV_IMAGE_SAMPLING_AUTO;
#if TARGET_OS_OSX
    self.wantsLayer = YES;
#else
    if (@available(iOS 17.0, *)) {
      [self registerForTraitChanges:@[ [UITraitDisplayScale class] ] withAction:@selector(_nvNotifyGeometryChanged)];
    }
#endif
  }
  return self;
}

- (void)_nvNotifyGeometryChanged {
  const CGSize sz = self.bounds.size;
  const CGFloat scale = nv::apple::backing_scale(self);
  if (std::abs(sz.width - _nvLastSize.width) <= 0.25 && std::abs(sz.height - _nvLastSize.height) <= 0.25 &&
      std::abs(scale - _nvLastScale) <= 1e-3) return;
  _nvLastSize = sz;
  _nvLastScale = scale;
  if (self.nvOnGeometryChange != nil) self.nvOnGeometryChange(self);
}

#if TARGET_OS_OSX
- (BOOL)isFlipped { return YES; }
- (BOOL)wantsUpdateLayer { return NO; }
- (void)setImage:(NvPlatformImage *)image { if (_image != image) { _image = image; [self setNeedsDisplay:YES]; } }
- (void)setContentTintColor:(NSColor *)c {
  if (_contentTintColor == c || (_contentTintColor != nil && [_contentTintColor isEqual:c])) return;
  _contentTintColor = c;
  [self setNeedsDisplay:YES];
}
- (void)setNvFit:(uint32_t)v { if (_nvFit != v) { _nvFit = v; [self setNeedsDisplay:YES]; } }
- (void)setNvSampling:(uint32_t)v { if (_nvSampling != v) { _nvSampling = v; [self setNeedsDisplay:YES]; } }
- (void)setNvBorderRadius:(float)v { if (_nvBorderRadius != v) { _nvBorderRadius = v; [self setNeedsDisplay:YES]; } }
- (void)setFrameSize:(NSSize)s { [super setFrameSize:s]; [self _nvNotifyGeometryChanged]; [self setNeedsDisplay:YES]; }
- (void)layout { [super layout]; [self _nvNotifyGeometryChanged]; }
- (void)viewDidChangeBackingProperties { [super viewDidChangeBackingProperties]; [self _nvNotifyGeometryChanged]; [self setNeedsDisplay:YES]; }
- (void)viewDidMoveToWindow { [super viewDidMoveToWindow]; if (self.window != nil) [self _nvNotifyGeometryChanged]; }
- (NSView *)hitTest:(NSPoint)point { return nv::apple::takes_node_presses(self) ? [super hitTest:point] : nil; }

- (void)drawRect:(NSRect)dirtyRect {
  (void)dirtyRect;
  if (_image == nil) return;
  const CGRect bounds = self.bounds;
  if (bounds.size.width <= 0.0 || bounds.size.height <= 0.0) return;
  CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
  CGImageRef cg = ctx != nullptr ? [_image CGImageForProposedRect:nullptr context:nil hints:nil] : nullptr;
  if (cg == nullptr) return;

  const CGSize nat = _image.size;
  const float nw = nat.width > 0.0 ? static_cast<float>(nat.width) : static_cast<float>(CGImageGetWidth(cg));
  const float nh = nat.height > 0.0 ? static_cast<float>(nat.height) : static_cast<float>(CGImageGetHeight(cg));
  const auto unclipped = nv::media_fit::unclipped_image_dest_rect(
      static_cast<float>(bounds.size.width), static_cast<float>(bounds.size.height), nw, nh, _nvFit);
  if (!unclipped) return;
  const CGRect destRect = CGRectMake((*unclipped)[0], (*unclipped)[1], (*unclipped)[2], (*unclipped)[3]);

  CGContextSaveGState(ctx);
  const CGFloat radius = std::clamp(static_cast<CGFloat>(_nvBorderRadius), CGFloat{0.0},
                                    std::min(bounds.size.width, bounds.size.height) * 0.5);
  if (radius > 0.0) {
    CGPathRef clipPath = CGPathCreateWithRoundedRect(bounds, radius, radius, nullptr);
    CGContextAddPath(ctx, clipPath);
    CGContextClip(ctx);
    CGPathRelease(clipPath);
  } else {
    CGContextClipToRect(ctx, bounds);
  }

  const float scale = static_cast<float>(nv::apple::backing_scale(self));
  const auto [is_exact, is_minifying] = nv::media_fit::compute_matrix_sampling_flags(
      scale, 0.0f, 0.0f, scale, 0.0f, 0.0f, 1.0f,
      static_cast<float>(destRect.size.width), static_cast<float>(destRect.size.height),
      static_cast<float>(CGImageGetWidth(cg)), static_cast<float>(CGImageGetHeight(cg)), true);
  CGInterpolationQuality iq = kCGInterpolationDefault;
  switch (nv::media_fit::resolve_sampling_mode(_nvSampling, is_exact, is_minifying)) {
    case nv::media_fit::ResolvedSampling::Nearest: iq = kCGInterpolationNone; break;
    case nv::media_fit::ResolvedSampling::Linear: iq = kCGInterpolationLow; break;
    case nv::media_fit::ResolvedSampling::Trilinear: iq = kCGInterpolationMedium; break;
    case nv::media_fit::ResolvedSampling::Cubic: iq = kCGInterpolationHigh; break;
  }
  CGContextSetInterpolationQuality(ctx, iq);

  // `isFlipped == YES` uses top-down Y; flip locally around `destRect` so `CGImage` draws upright.
  CGContextTranslateCTM(ctx, destRect.origin.x, destRect.origin.y + destRect.size.height);
  CGContextScaleCTM(ctx, 1.0, -1.0);
  const CGRect localRect = CGRectMake(0.0, 0.0, destRect.size.width, destRect.size.height);
  if (_contentTintColor != nil) {
    const CGImageAlphaInfo ai = CGImageGetAlphaInfo(cg);
    if (ai != kCGImageAlphaNone && ai != kCGImageAlphaNoneSkipLast && ai != kCGImageAlphaNoneSkipFirst) {
      CGContextClipToMask(ctx, localRect, cg);
    }
    CGContextSetFillColorWithColor(ctx, _contentTintColor.CGColor);
    CGContextFillRect(ctx, localRect);
  } else {
    CGContextDrawImage(ctx, localRect, cg);
  }
  CGContextRestoreGState(ctx);
}
#else
- (void)layoutSubviews { [super layoutSubviews]; [self _nvNotifyGeometryChanged]; }
- (void)didMoveToWindow { [super didMoveToWindow]; if (self.window != nil) [self _nvNotifyGeometryChanged]; }
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
- (void)traitCollectionDidChange:(nullable UITraitCollection *)prev {
  [super traitCollectionDidChange:prev];
  if (@available(iOS 17.0, *)) return;
  if (prev != nil && prev.displayScale != self.traitCollection.displayScale) [self _nvNotifyGeometryChanged];
}
#pragma clang diagnostic pop
#endif

- (void)_nvHandleImagePress:(NvAppleNodePressRecognizer *)recognizer {
  if (self.nvHost == nil || self.nvNodeId == 0u) return;
  CGPoint pt = [recognizer locationInView:self];
#if TARGET_OS_OSX
  if (!self.isFlipped) pt.y = self.bounds.size.height - pt.y;
#endif
  [self.nvHost dispatchPressOnNodeId:self.nvNodeId x:static_cast<float>(pt.x) y:static_cast<float>(pt.y)];
}

@end

namespace nv::image::apple {

namespace {

constexpr size_t kInlineImageCacheLimit = 256u;

struct ImageNodeState {
  __weak NvAppleImageView *view = nil;
  NvPlatformImage *image = nil;
  NvAppleResourceProvider resources = nil;
  uint32_t resource = 0u, epoch = 0u, fit = NV_IMAGE_FIT_COVER, sampling = NV_IMAGE_SAMPLING_AUTO;
  uint32_t tint_rgba = 0u, requested_fit = NV_IMAGE_FIT_COVER;
  uint64_t request_seq = 0u;
  float border_radius = 0.0f;
  uint16_t requested_bucket = 0u;
  bool has_tint = false, has_request = false, pending_request = false;
};

uint16_t compute_request_bucket(CGSize box_size, CGFloat scale, uint32_t fit,
                                NvPlatformImage *_Nullable current_image) noexcept {
  if (fit == NV_IMAGE_FIT_NONE) return 0u;
  const CGSize target_px = CGSizeMake(std::max<CGFloat>(0.0, box_size.width * scale),
                                      std::max<CGFloat>(0.0, box_size.height * scale));
  if (target_px.width <= 0.0 || target_px.height <= 0.0) return 0u;
  if (current_image != nil) {
    const CGSize nat = current_image.size;
    if (nat.width > 0.0 && nat.height > 0.0) return compute_image_target_bucket(nat, target_px, fit);
  }
  return quantize_image_bucket(static_cast<uint32_t>(std::ceil(std::max(target_px.width, target_px.height))));
}

#if !TARGET_OS_OSX
void apply_uikit_sampling(NvAppleImageView *view, const ImageNodeState &st, CGSize box_size) {
  if (view.layer == nil) return;
  if (st.sampling == NV_IMAGE_SAMPLING_NEAREST) {
    view.layer.magnificationFilter = kCAFilterNearest;
    view.layer.minificationFilter = kCAFilterNearest;
    return;
  }
  if (st.sampling == NV_IMAGE_SAMPLING_LINEAR) {
    view.layer.magnificationFilter = kCAFilterLinear;
    view.layer.minificationFilter = kCAFilterLinear;
    return;
  }
  CGImageRef cg = st.image != nil ? st.image.CGImage : nullptr;
  const CGSize box = (box_size.width > 0.0 && box_size.height > 0.0) ? box_size : view.bounds.size;
  if (cg == nullptr || box.width <= 0.0 || box.height <= 0.0) {
    view.layer.magnificationFilter = kCAFilterLinear;
    view.layer.minificationFilter = kCAFilterTrilinear;
    return;
  }
  const CGSize nat = st.image.size;
  const float nw = nat.width > 0.0 ? static_cast<float>(nat.width) : static_cast<float>(CGImageGetWidth(cg));
  const float nh = nat.height > 0.0 ? static_cast<float>(nat.height) : static_cast<float>(CGImageGetHeight(cg));
  const auto unclipped = nv::media_fit::unclipped_image_dest_rect(
      static_cast<float>(box.width), static_cast<float>(box.height), nw, nh, st.fit);
  if (!unclipped) {
    view.layer.magnificationFilter = kCAFilterLinear;
    view.layer.minificationFilter = kCAFilterTrilinear;
    return;
  }
  const float scale = static_cast<float>(nv::apple::backing_scale(view));
  const auto [is_exact, is_minifying] = nv::media_fit::compute_matrix_sampling_flags(
      scale, 0.0f, 0.0f, scale, 0.0f, 0.0f, 1.0f, (*unclipped)[2], (*unclipped)[3],
      static_cast<float>(CGImageGetWidth(cg)), static_cast<float>(CGImageGetHeight(cg)), true);
  switch (nv::media_fit::resolve_sampling_mode(st.sampling, is_exact, is_minifying)) {
    case nv::media_fit::ResolvedSampling::Nearest:
      view.layer.magnificationFilter = kCAFilterNearest;
      view.layer.minificationFilter = kCAFilterNearest;
      break;
    case nv::media_fit::ResolvedSampling::Linear:
      view.layer.magnificationFilter = kCAFilterLinear;
      view.layer.minificationFilter = kCAFilterLinear;
      break;
    case nv::media_fit::ResolvedSampling::Trilinear:
    case nv::media_fit::ResolvedSampling::Cubic:
      view.layer.magnificationFilter = kCAFilterLinear;
      view.layer.minificationFilter = kCAFilterTrilinear;
      break;
  }
}
#endif

void apply_view_presentation(NvAppleImageView *view, const ImageNodeState &st, CGSize box_size) {
  if (view == nil) return;
  view.nvFit = st.fit;
  view.nvSampling = st.sampling;
  view.nvBorderRadius = st.border_radius;
#if TARGET_OS_OSX
  if (view.image != st.image) view.image = st.image;
  view.contentTintColor = st.has_tint ? nv::apple::color_from_rgba(st.tint_rgba) : nil;
  apply_image_fit(view, st.fit, st.border_radius, box_size);
#else
  if (st.has_tint && st.image != nil) {
    view.tintColor = nv::apple::color_from_rgba(st.tint_rgba);
    view.image = [st.image imageWithRenderingMode:UIImageRenderingModeAlwaysTemplate];
  } else {
    view.tintColor = nil;
    view.image = st.image != nil ? [st.image imageWithRenderingMode:UIImageRenderingModeAlwaysOriginal] : nil;
  }
  apply_image_fit(view, st.fit, st.border_radius, box_size);
  apply_uikit_sampling(view, st, box_size);
#endif
}

struct ImagePluginSharedState : std::enable_shared_from_this<ImagePluginSharedState> {
  std::unordered_map<uint32_t, ImageNodeState> nodes;
  std::unordered_map<uint32_t, NvPlatformImage *> inline_images;
  std::shared_ptr<AppleImageCache> encoded_images =
      std::make_shared<AppleImageCache>(64u, 32u * 1024u * 1024u);

  NvPlatformImage *_Nullable load_image(ImageNodeState &st, uint32_t node_id, NvAppleImageView *view,
                                         uint32_t resource, uint32_t fit, CGSize box_size,
                                         NvAppleResourceProvider _Nullable resources, bool *out_pending) {
    if (out_pending) *out_pending = false;
    if (const auto hit = inline_images.find(resource); hit != inline_images.end()) return hit->second;
    if (!resources) return nil;
    NSData *bytes = resources(resource, nv::image::kImageSrcKind.value);
    if (bytes == nil || bytes.length == 0u) return nil;
    const auto src = nv::image::decode_image_src(
        std::span<const uint8_t>(static_cast<const uint8_t *>(bytes.bytes), bytes.length));
    if (!src) return nil;

    const CGFloat scale = nv::apple::backing_scale(view);
    const CGSize target_px = CGSizeMake(std::max<CGFloat>(0.0, box_size.width * scale),
                                        std::max<CGFloat>(0.0, box_size.height * scale));
    const uint64_t req_seq = ++st.request_seq;
    const uint32_t req_epoch = st.epoch;
    std::weak_ptr<ImagePluginSharedState> weak_state = weak_from_this();
    __weak NvAppleImageView *weak_view = view;
    ImageSink sink = ^BOOL(NvPlatformImage *image) {
      const auto strong_state = weak_state.lock();
      NvAppleImageView *strong_view = weak_view;
      return strong_state && strong_view != nil &&
             strong_state->deliver(image, node_id, strong_view, req_epoch, resource, req_seq);
    };

    auto request = std::make_shared<ImageRequest>();
    request->target_px = target_px;
    request->fit = fit;
    if (src->is_url()) {
      request->url = std::string(src->url);
      NvPlatformImage *imm = issue_image_request(std::move(request), sink);
      if (out_pending) *out_pending = (imm == nil);
      return imm;
    }
    if (src->encoded.empty()) return nil;
    NSData *enc_data = [NSData dataWithBytes:src->encoded.data() length:src->encoded.size()];
    if (is_tiny_encoded(enc_data)) {
      NvPlatformImage *image = decode_image_data_scaled(enc_data, target_px, fit);
      if (image != nil) {
        if (inline_images.size() >= kInlineImageCacheLimit) inline_images.clear();
        inline_images.emplace(resource, image);
      }
      return image;
    }
    request->encoded = enc_data;
    request->encoded_key = encoded_bytes_cache_key(src->encoded);
    request->encoded_cache = encoded_images;
    NvPlatformImage *imm = issue_image_request(std::move(request), sink);
    if (out_pending) *out_pending = (imm == nil);
    return imm;
  }

  BOOL deliver(NvPlatformImage *_Nullable image, uint32_t node_id, NvAppleImageView *view,
               uint32_t epoch, uint32_t resource, uint64_t seq) {
    auto it = nodes.find(node_id);
    if (it == nodes.end()) return NO;
    ImageNodeState &st = it->second;
    if (st.view != view || st.epoch != epoch || st.resource != resource || st.request_seq != seq) return NO;
    if (image == nil) return YES;
    st.image = image;
    st.pending_request = false;
    const CGSize box_size = view.bounds.size;
    if (box_size.width > 0.0 && box_size.height > 0.0) {
      st.requested_bucket = compute_request_bucket(box_size, nv::apple::backing_scale(view), st.fit, st.image);
    }
    apply_view_presentation(view, st, box_size);
    return YES;
  }

  void on_geometry_change(uint32_t node_id, NvAppleImageView *view) {
    auto it = nodes.find(node_id);
    if (it == nodes.end() || it->second.view != view) return;
    ImageNodeState &st = it->second;
    const CGSize box_size = view.bounds.size;
    apply_view_presentation(view, st, box_size);
    if (!st.has_request || st.resource == 0u || st.resources == nil ||
        box_size.width <= 0.0 || box_size.height <= 0.0) return;
    const uint16_t bucket = compute_request_bucket(box_size, nv::apple::backing_scale(view), st.fit, st.image);
    if (bucket == st.requested_bucket) return;
    st.requested_bucket = bucket;
    bool pending = false;
    NvPlatformImage *loaded = load_image(st, node_id, view, st.resource, st.fit, box_size, st.resources, &pending);
    st.pending_request = pending;
    if (loaded != nil) {
      st.image = loaded;
      st.requested_bucket = compute_request_bucket(box_size, nv::apple::backing_scale(view), st.fit, st.image);
      apply_view_presentation(view, st, box_size);
    }
  }
};

void apply_image_accessibility(NvAppleImageView *view, const nv::apple::NodeSemantics *sem, std::string_view alt) {
  if (view == nil) return;
  const bool is_hidden = sem != nullptr && sem->hidden;
  const bool has_explicit_role = sem != nullptr && sem->explicit_role;
  const bool has_explicit_label = sem != nullptr && sem->has_explicit_label;
#if TARGET_OS_OSX
  if (!is_hidden && !has_explicit_role && (sem == nullptr || sem->role == nv::apple::A11yRole::Group)) {
    view.accessibilityElement = YES;
    view.accessibilityRole = NSAccessibilityImageRole;
  }
  if (!has_explicit_label) view.accessibilityLabel = alt.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(alt);
#else
  if (!is_hidden && !has_explicit_role && (sem == nullptr || sem->role == nv::apple::A11yRole::Group)) {
    view.isAccessibilityElement = YES;
    view.accessibilityTraits |= UIAccessibilityTraitImage;
  }
  if (!has_explicit_label) view.accessibilityLabel = alt.empty() ? nil : nv::apple::nsstring_or_nil_from_utf8(alt);
#endif
}

class ImageViewComponent final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NV_TABLE_IMAGE_KEY; }
  bool needs_view_data() const noexcept override { return true; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NV_TABLE_IMAGE_DESC);
    const uint32_t epoch = scene.scene_epoch();
    if (!has_epoch_ || last_epoch_ != epoch) {
      state_->inline_images.clear();
      last_epoch_ = epoch;
      has_epoch_ = true;
    } else {
      for (const uint32_t id : scene.dirty_resources()) state_->inline_images.erase(id);
    }
  }

  uint32_t resource_id(uint32_t node_index) const noexcept override {
    const nv::host::RowRef row = table_.at(node_index);
    return row.present() ? row.bits(NV_TABLE_IMAGE_SRC) : 0u;
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    NvAppleImageView *image = [[NvAppleImageView alloc] initWithFrame:CGRectZero];
    std::weak_ptr<ImagePluginSharedState> weak_state = state_;
    const uint32_t node_id = ctx.node_id;
    image.nvOnGeometryChange = ^(NvAppleImageView *view) {
      if (const auto strong = weak_state.lock()) strong->on_geometry_change(node_id, view);
    };
    return image;
  }

  void update_view(NvPlatformView *_Nonnull view, const nv::apple::TablePluginContext &ctx) override {
    if (![view isKindOfClass:[NvAppleImageView class]] || ctx.scene == nullptr) return;
    NvAppleImageView *iv = (NvAppleImageView *)view;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) {
      iv.image = nil;
#if TARGET_OS_OSX
      iv.contentTintColor = nil;
#else
      iv.tintColor = nil;
#endif
      if (auto it = state_->nodes.find(ctx.node_id); it != state_->nodes.end()) {
        it->second.request_seq += 1u;
        state_->nodes.erase(it);
      }
      return;
    }

    const uint32_t src_id = row.bits(NV_TABLE_IMAGE_SRC);
    const uint32_t fit = row.bits(NV_TABLE_IMAGE_FIT);
    const uint32_t sampling = row.bits(NV_TABLE_IMAGE_SAMPLING);
    const auto tint = row.opt_color(NV_TABLE_IMAGE_TINT);
    const std::string_view alt = row.str(NV_TABLE_IMAGE_ALT, *ctx.scene);
    const float border_radius = ctx.view_data != nullptr ? ctx.view_data->style.border_radius : 0.0f;
    const CGSize box_size = (ctx.view_data != nullptr && ctx.view_data->frame.size.width > 0.0 &&
                             ctx.view_data->frame.size.height > 0.0) ? ctx.view_data->frame.size : iv.bounds.size;
    const uint32_t epoch = ctx.scene->scene_epoch();
    const uint32_t tint_rgba = tint ? tint->packed : 0u;

    ImageNodeState &st = state_->nodes[ctx.node_id];
    st.view = iv; st.fit = fit; st.sampling = sampling; st.border_radius = border_radius;
    st.has_tint = (tint_rgba >> 24u) != 0u; st.tint_rgba = tint_rgba;
    if (ctx.resources != nil) st.resources = ctx.resources;

    if (src_id == 0u) {
      st.image = nil; st.resource = 0u; st.epoch = epoch;
      st.has_request = false; st.pending_request = false; st.request_seq += 1u;
    } else {
      const bool dirty = ctx.scene->resource_dirty(src_id);
      const bool source_changed = !st.has_request || st.resource != src_id || st.epoch != epoch || dirty;
      const CGFloat scale = nv::apple::backing_scale(iv);
      const uint16_t bucket = compute_request_bucket(box_size, scale, fit, source_changed ? nil : st.image);
      if (source_changed || st.requested_fit != fit || st.requested_bucket != bucket) {
        st.resource = src_id; st.epoch = epoch; st.requested_fit = fit; st.requested_bucket = bucket;
        st.has_request = true;
        bool pending = false;
        NvPlatformImage *loaded = state_->load_image(st, ctx.node_id, iv, src_id, fit, box_size, ctx.resources, &pending);
        st.pending_request = pending;
        if (source_changed || loaded != nil) st.image = loaded;
        if (st.image != nil) st.requested_bucket = compute_request_bucket(box_size, scale, fit, st.image);
      }
    }

    apply_view_presentation(iv, st, box_size);
    const bool interactive = ctx.view_data != nullptr && ctx.view_data->interactive;
    iv.nvHost = ctx.host;
    iv.nvNodeId = ctx.node_id;
#if !TARGET_OS_OSX
    iv.userInteractionEnabled = interactive ? YES : NO;
#endif
    if (interactive) {
      if (!nv::apple::takes_node_presses(iv)) {
        [iv addGestureRecognizer:[[NvAppleNodePressRecognizer alloc] initWithTarget:iv
                                                                              action:@selector(_nvHandleImagePress:)]];
      }
    } else if (nv::apple::takes_node_presses(iv)) {
      for (id gr in [iv.gestureRecognizers copy]) {
        if ([gr isKindOfClass:[NvAppleNodePressRecognizer class]]) [iv removeGestureRecognizer:gr];
      }
    }
    apply_image_accessibility(iv, ctx.view_data != nullptr ? &ctx.view_data->semantics : nullptr, alt);
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    if ([view isKindOfClass:[NvAppleImageView class]]) {
      NvAppleImageView *iv = (NvAppleImageView *)view;
      iv.nvHost = nil; iv.nvNodeId = 0u; iv.nvOnGeometryChange = nil; iv.image = nil;
#if TARGET_OS_OSX
      iv.contentTintColor = nil;
#else
      iv.tintColor = nil;
#endif
      for (id gr in [iv.gestureRecognizers copy]) {
        if ([gr isKindOfClass:[NvAppleNodePressRecognizer class]]) [iv removeGestureRecognizer:gr];
      }
    }
    if (auto it = state_->nodes.find(node_id); it != state_->nodes.end()) {
      it->second.request_seq += 1u;
      state_->nodes.erase(it);
    }
  }

  void clear() noexcept override {
    state_->inline_images.clear();
    state_->encoded_images->clear();
    for (auto &[_, st] : state_->nodes) {
      st.has_request = false; st.pending_request = false; st.request_seq += 1u;
    }
  }

  void on_memory_pressure(NvMemoryPressureLevel level) noexcept override {
    state_->encoded_images->trim_memory(level);
#if TARGET_OS_OSX
    if (level == NV_MEMORY_PRESSURE_CRITICAL) {
      state_->inline_images.clear();
      trim_all_image_caches(level);
    } else if (level == NV_MEMORY_PRESSURE_MODERATE) {
      shared_image_cache().trim_memory(level);
    }
#else
    trim_all_image_caches(level);
    if (level == NV_MEMORY_PRESSURE_CRITICAL || level == NV_MEMORY_PRESSURE_BACKGROUND) {
      state_->inline_images.clear();
    }
#endif
  }

 private:
  nv::host::BoundTable table_;
  std::shared_ptr<ImagePluginSharedState> state_ = std::make_shared<ImagePluginSharedState>();
  uint32_t last_epoch_ = 0u;
  bool has_epoch_ = false;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_image_view_component() {
  return std::make_shared<ImageViewComponent>();
}

}  // namespace nv::image::apple

#import "NveAppleImagePlugin.h"
#import "NveAppleComponentHost.h"
#import "NveAppleNodePress.h"

#include <nve/host/bound_table.hpp>
#include <nve/image/image_source.hpp>
#include <nve/image/nve_image_tables.generated.h>

#include <algorithm>
#include <cstdint>
#include <memory>
#include <span>
#include <string>
#include <unordered_map>

@interface NveAppleImageView ()
@property (nonatomic, weak, nullable) NveAppleComponentHost *nveHost;
@property (nonatomic, assign) uint32_t nveNodeId;
@end

@implementation NveAppleImageView
#if TARGET_OS_OSX
- (NSView *)hitTest:(NSPoint)point {
  return nve::apple::takes_node_presses(self) ? [super hitTest:point] : nil;
}
#endif
- (void)_nveHandleImagePress:(NveAppleNodePressRecognizer *)recognizer {
  if (self.nveHost == nil || self.nveNodeId == 0u) return;
  const CGPoint pt = [recognizer locationInView:self];
  [self.nveHost dispatchPressOnNodeId:self.nveNodeId x:static_cast<float>(pt.x) y:static_cast<float>(pt.y)];
}
@end

namespace nve::image::apple {

namespace {

constexpr size_t kInlineImageCacheLimit = 256u;

struct ImageNodeState {
  __weak NveAppleImageView *view = nil;
  NvePlatformImage *image = nil;
  uint32_t resource = 0u;
  uint32_t epoch = 0u;
  uint64_t request_seq = 0u;
  uint32_t fit = NVE_IMAGE_FIT_COVER;
  float border_radius = 0.0f;
};

struct ImagePluginSharedState {
  std::unordered_map<uint32_t, ImageNodeState> nodes;
  std::unordered_map<uint32_t, NvePlatformImage *> inline_images;
  std::shared_ptr<AppleImageCache> encoded_images =
      std::make_shared<AppleImageCache>(64u, 32u * 1024u * 1024u);

  BOOL deliver(NvePlatformImage *_Nullable image, uint32_t node_id, NveAppleImageView *view,
               uint32_t epoch, uint32_t resource, uint64_t seq) {
    auto it = nodes.find(node_id);
    if (it == nodes.end()) return NO;
    ImageNodeState &st = it->second;
    if (st.view != view || st.epoch != epoch || st.resource != resource || st.request_seq != seq) {
      return NO;
    }
    if (image == nil) return YES;
    st.image = image;
    view.image = image;
    apply_image_fit(view, st.fit, st.border_radius);
    return YES;
  }
};

void apply_image_accessibility(NveAppleImageView *view, const nve::apple::NodeSemantics *sem,
                               std::string_view alt) {
  if (view == nil) return;
  const bool has_explicit_role = sem != nullptr && sem->explicit_role;
  const bool has_explicit_label = sem != nullptr && sem->has_explicit_label;
#if TARGET_OS_OSX
  if (!has_explicit_role && (sem == nullptr || sem->role == nve::apple::A11yRole::Group)) {
    view.accessibilityElement = YES;
    view.accessibilityRole = NSAccessibilityImageRole;
  }
  if (!has_explicit_label && !alt.empty()) {
    view.accessibilityLabel = nve::apple::nsstring_or_nil_from_utf8(alt);
  }
#else
  if (!has_explicit_role && (sem == nullptr || sem->role == nve::apple::A11yRole::Group)) {
    view.isAccessibilityElement = YES;
    view.accessibilityTraits |= UIAccessibilityTraitImage;
  }
  if (!has_explicit_label && !alt.empty()) {
    view.accessibilityLabel = nve::apple::nsstring_or_nil_from_utf8(alt);
  }
#endif
}

class ImageViewComponent final : public nve::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return NVE_TABLE_IMAGE_KEY; }
  bool needs_view_data() const noexcept override { return true; }

  void bind(const nve::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NVE_TABLE_IMAGE_DESC);
    const uint32_t epoch = scene.scene_epoch();
    if (!has_epoch_ || last_epoch_ != epoch) {
      state_->inline_images.clear();
      last_epoch_ = epoch;
      has_epoch_ = true;
    } else {
      for (const uint32_t id : scene.dirty_resources()) {
        state_->inline_images.erase(id);
      }
    }
  }

  uint32_t resource_id(uint32_t node_index) const noexcept override {
    const nve::host::RowRef row = table_.at(node_index);
    return row.present() ? row.bits(NVE_TABLE_IMAGE_SRC) : 0u;
  }

  NvePlatformView *_Nullable create_view(const nve::apple::TablePluginContext &ctx) override {
    (void)ctx;
    NveAppleImageView *image = [[NveAppleImageView alloc] initWithFrame:CGRectZero];
#if TARGET_OS_OSX
    image.imageFrameStyle = NSImageFrameNone;
    image.imageAlignment = NSImageAlignCenter;
    image.wantsLayer = YES;
#endif
    return image;
  }

  void update_view(NvePlatformView *_Nonnull view, const nve::apple::TablePluginContext &ctx) override {
    if (![view isKindOfClass:[NveAppleImageView class]] || ctx.scene == nullptr) return;
    NveAppleImageView *iv = (NveAppleImageView *)view;
    const nve::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) return;

    const uint32_t src_id = row.bits(NVE_TABLE_IMAGE_SRC);
    const uint32_t fit = row.bits(NVE_TABLE_IMAGE_FIT);
    const auto tint = row.opt_color(NVE_TABLE_IMAGE_TINT);
    const std::string_view alt = row.str(NVE_TABLE_IMAGE_ALT, *ctx.scene);
    const float border_radius = ctx.view_data != nullptr ? ctx.view_data->style.border_radius : 0.0f;
    const CGSize box_size = ctx.view_data != nullptr ? ctx.view_data->frame.size : iv.bounds.size;
    const uint32_t epoch = ctx.scene->scene_epoch();

    ImageNodeState &st = state_->nodes[ctx.node_id];
    st.view = iv;
    st.fit = fit;
    st.border_radius = border_radius;

    if (src_id == 0u) {
      st.image = nil;
      st.resource = 0u;
      st.epoch = epoch;
      st.request_seq += 1u;
    } else if (st.image == nil || st.resource != src_id || st.epoch != epoch ||
               ctx.scene->resource_dirty(src_id)) {
      st.resource = src_id;
      st.epoch = epoch;
      st.image = load_image(st, ctx.node_id, iv, src_id, fit, box_size, ctx.resources);
    }

    if (iv.image != st.image) iv.image = st.image;
    apply_image_fit(iv, fit, border_radius);
    const uint32_t tint_rgba = tint ? tint->packed : 0u;
#if TARGET_OS_OSX
    iv.contentTintColor = (tint_rgba >> 24u) != 0u ? nve::apple::color_from_rgba(tint_rgba) : nil;
#else
    iv.tintColor = (tint_rgba >> 24u) != 0u ? nve::apple::color_from_rgba(tint_rgba) : nil;
#endif
    const bool interactive = ctx.view_data != nullptr && ctx.view_data->interactive;
    iv.nveHost = ctx.host;
    iv.nveNodeId = ctx.node_id;
#if !TARGET_OS_OSX
    iv.userInteractionEnabled = interactive ? YES : NO;
#endif
    if (interactive) {
      if (!nve::apple::takes_node_presses(iv)) {
        [iv addGestureRecognizer:[[NveAppleNodePressRecognizer alloc] initWithTarget:iv
                                                                              action:@selector(_nveHandleImagePress:)]];
      }
    } else if (nve::apple::takes_node_presses(iv)) {
      for (id gr in [iv.gestureRecognizers copy]) {
        if ([gr isKindOfClass:[NveAppleNodePressRecognizer class]]) [iv removeGestureRecognizer:gr];
      }
    }
    apply_image_accessibility(iv, ctx.view_data != nullptr ? &ctx.view_data->semantics : nullptr, alt);
  }

  void destroy_view(NvePlatformView *_Nonnull view, uint32_t node_id) override {
    (void)view;
    if (auto it = state_->nodes.find(node_id); it != state_->nodes.end()) {
      it->second.request_seq += 1u;
      state_->nodes.erase(it);
    }
  }

  void clear() noexcept override {
    state_->inline_images.clear();
    state_->encoded_images->clear();
  }

  void on_memory_pressure(NveMemoryPressureLevel level) noexcept override {
    trim_all_image_caches(level);
    if (level == NVE_MEMORY_PRESSURE_CRITICAL || level == NVE_MEMORY_PRESSURE_BACKGROUND) {
      clear();
    }
  }

 private:
  NvePlatformImage *_Nullable load_image(ImageNodeState &st, uint32_t node_id, NveAppleImageView *view,
                                         uint32_t resource, uint32_t fit, CGSize box_size,
                                         NveAppleResourceProvider _Nullable resources) {
    if (const auto hit = state_->inline_images.find(resource); hit != state_->inline_images.end()) {
      return hit->second;
    }
    if (!resources) return nil;
    NSData *bytes = resources(resource, nve::image::kImageSrcKind.value);
    if (bytes == nil || bytes.length == 0u) return nil;
    const std::span<const uint8_t> raw(static_cast<const uint8_t *>(bytes.bytes), bytes.length);
    const std::optional<nve::image::ImageSource> src = nve::image::decode_image_src(raw);
    if (!src) return nil;

    const CGFloat scale = nve::apple::backing_scale(view);
    const CGSize target_px = CGSizeMake(
        std::max<CGFloat>(0.0, box_size.width * scale),
        std::max<CGFloat>(0.0, box_size.height * scale));
    const uint64_t req_seq = ++st.request_seq;
    const uint32_t req_epoch = st.epoch;
    std::weak_ptr<ImagePluginSharedState> weak_state = state_;
    __weak NveAppleImageView *weak_view = view;
    ImageSink sink = ^BOOL(NvePlatformImage *image) {
      const auto strong_state = weak_state.lock();
      NveAppleImageView *strong_view = weak_view;
      return strong_state && strong_view != nil &&
             strong_state->deliver(image, node_id, strong_view, req_epoch, resource, req_seq);
    };

    auto request = std::make_shared<ImageRequest>();
    request->target_px = target_px;
    request->fit = fit;
    if (src->is_url()) {
      request->url = std::string(src->url);
      return issue_image_request(std::move(request), sink);
    }
    if (src->encoded.empty()) return nil;
    NSData *enc_data = [NSData dataWithBytes:src->encoded.data() length:src->encoded.size()];
    if (is_tiny_encoded(enc_data)) {
      NvePlatformImage *image = decode_image_data_scaled(enc_data, target_px, fit);
      if (image != nil) {
        if (state_->inline_images.size() >= kInlineImageCacheLimit) state_->inline_images.clear();
        state_->inline_images.emplace(resource, image);
      }
      return image;
    }
    request->encoded = enc_data;
    request->encoded_key = encoded_bytes_cache_key(src->encoded);
    request->encoded_cache = state_->encoded_images;
    return issue_image_request(std::move(request), sink);
  }

  nve::host::BoundTable table_;
  std::shared_ptr<ImagePluginSharedState> state_ = std::make_shared<ImagePluginSharedState>();
  uint32_t last_epoch_ = 0u;
  bool has_epoch_ = false;
};

}  // namespace

std::shared_ptr<nve::apple::NativeViewComponent> make_image_view_component() {
  return std::make_shared<ImageViewComponent>();
}

}  // namespace nve::image::apple

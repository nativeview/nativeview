#import <nv/gpu_canvas/apple/plugin.h>

#import <CoreGraphics/CoreGraphics.h>
#import <IOSurface/IOSurfaceRef.h>
#import <QuartzCore/QuartzCore.h>
#import <dispatch/dispatch.h>

#include <nv/gpu_canvas/nv_gpu_canvas_tables.generated.h>
#include <nv/host/bound_table.hpp>

#include <cstdint>
#include <memory>
#include <unordered_map>
#include <vector>

namespace {

using nv::gpu_canvas::FrameKind;
using nv::gpu_canvas::FrameStore;
using nv::gpu_canvas::OwnedFrame;
using nv::hybrid::GpuSurfacePixelFormat;

void release_owned_frame_provider(void *info, const void *data, size_t size) noexcept {
  (void)data;
  (void)size;
  delete static_cast<std::shared_ptr<const OwnedFrame> *>(info);
}

CGImageRef create_cpu_cgimage(const std::shared_ptr<const OwnedFrame> &frame) noexcept {
  if (!frame || frame->kind() != FrameKind::Cpu) return nullptr;
  const auto bytes = frame->cpu_bytes();
  const uint32_t w = frame->width();
  const uint32_t h = frame->height();
  const uint32_t stride = frame->stride_bytes();
  if (bytes.empty() || w == 0u || h == 0u || stride < w * 4u) return nullptr;
  if (static_cast<uint64_t>(stride) * static_cast<uint64_t>(h) > bytes.size()) return nullptr;

  auto *holder = new std::shared_ptr<const OwnedFrame>(frame);
  CGDataProviderRef provider =
      CGDataProviderCreateWithData(holder, bytes.data(), bytes.size(), &release_owned_frame_provider);
  if (provider == nullptr) {
    delete holder;
    return nullptr;
  }

  CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  if (cs == nullptr) cs = CGColorSpaceCreateDeviceRGB();
  if (cs == nullptr) {
    CGDataProviderRelease(provider);
    return nullptr;
  }

  const CGBitmapInfo bitmap_info =
      frame->pixel_format() == GpuSurfacePixelFormat::Bgra8
          ? static_cast<CGBitmapInfo>(static_cast<uint32_t>(kCGBitmapByteOrder32Little) |
                                      static_cast<uint32_t>(kCGImageAlphaFirst))
          : static_cast<CGBitmapInfo>(static_cast<uint32_t>(kCGBitmapByteOrder32Big) |
                                      static_cast<uint32_t>(kCGImageAlphaLast));

  CGImageRef cg = CGImageCreate(w, h, 8u, 32u, stride, cs, bitmap_info, provider, nullptr, true,
                                kCGRenderingIntentDefault);
  CGColorSpaceRelease(cs);
  CGDataProviderRelease(provider);
  return cg;
}

}  // namespace

@interface NvAppleGpuSurfaceView ()
- (void)_nvApplyFrame:(std::shared_ptr<const OwnedFrame>)frame;
@end

@implementation NvAppleGpuSurfaceView {
  std::shared_ptr<const OwnedFrame> _retainedFrame;
  uint64_t _presentedFrameSeq;
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
#if TARGET_OS_OSX
    self.wantsLayer = YES;
    if (self.layer != nil) {
      self.layer.geometryFlipped = YES;
      self.layer.contentsGravity = kCAGravityResizeAspect;
      self.layer.masksToBounds = YES;
    }
#else
    self.clipsToBounds = YES;
    self.layer.contentsGravity = kCAGravityResizeAspect;
    self.layer.masksToBounds = YES;
#endif
  }
  return self;
}

#if TARGET_OS_OSX
- (BOOL)isFlipped {
  return YES;
}

- (CALayer *)makeBackingLayer {
  CALayer *layer = [CALayer layer];
  layer.geometryFlipped = YES;
  layer.contentsGravity = kCAGravityResizeAspect;
  layer.masksToBounds = YES;
  return layer;
}
#endif

- (uint64_t)nvPresentedFrameSeq {
  return _presentedFrameSeq;
}

- (void)nvClearFrame {
  CALayer *layer = self.layer;
  if (layer != nil) {
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    layer.contents = nil;
    [CATransaction commit];
  }
  _retainedFrame.reset();
  _presentedFrameSeq = 0u;
}

- (void)_nvApplyFrame:(std::shared_ptr<const OwnedFrame>)frame {
  if (!frame) {
    [self nvClearFrame];
    return;
  }

  CALayer *layer = self.layer;
  if (layer == nil) {
#if TARGET_OS_OSX
    self.wantsLayer = YES;
    layer = self.layer;
#endif
  }
  if (layer == nil) return;

  // Keep previous frame alive across the CATransaction swap so `layer.contents` never dangles.
  std::shared_ptr<const OwnedFrame> prevFrame = _retainedFrame;

  if (frame->kind() == FrameKind::IoSurface && frame->iosurface_handle() != nullptr) {
    IOSurfaceRef surf = reinterpret_cast<IOSurfaceRef>(frame->iosurface_handle());
    _retainedFrame = frame;
    _presentedFrameSeq = frame->frame_seq();
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
#if TARGET_OS_OSX
    layer.geometryFlipped = YES;
#endif
    layer.contentsGravity = kCAGravityResizeAspect;
    layer.contents = (__bridge id)surf;
    [CATransaction commit];
    prevFrame.reset();
    return;
  }

  if (frame->kind() == FrameKind::Cpu) {
    CGImageRef cg = create_cpu_cgimage(frame);
    if (cg == nullptr) {
      [self nvClearFrame];
      return;
    }
    _retainedFrame = frame;
    _presentedFrameSeq = frame->frame_seq();
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
#if TARGET_OS_OSX
    layer.geometryFlipped = YES;
#endif
    layer.contentsGravity = kCAGravityResizeAspect;
    layer.contents = (__bridge id)cg;
    [CATransaction commit];
    CGImageRelease(cg);
    prevFrame.reset();
    return;
  }

  [self nvClearFrame];
}

- (void)dealloc {
  // Always detach `layer.contents` before dropping `_retainedFrame` so CoreAnimation never holds
  // a dangling backing reference during view deallocation.
  [self nvClearFrame];
}

@end

namespace nv::gpu_canvas::apple {

namespace {

struct NodeBinding {
  __weak NvAppleGpuSurfaceView *view = nil;
  uint32_t surface_id = 0u;
  uint32_t frame_rev = 0u;
  const OwnedFrame *last_frame_ptr = nullptr;
};

struct PluginSharedState : std::enable_shared_from_this<PluginSharedState> {
  nv::gpu_canvas::FrameStoreRef store;
  std::unordered_map<uint32_t, NodeBinding> nodes;

  void refresh_surface(uint32_t surface_id) {
    if (surface_id == 0u) return;
    const auto frame = store.latest(surface_id);
    for (auto &[_, binding] : nodes) {
      if (binding.surface_id != surface_id) continue;
      NvAppleGpuSurfaceView *view = binding.view;
      if (view == nil) continue;
      if (binding.last_frame_ptr == frame.get()) continue;
      binding.last_frame_ptr = frame.get();
      [view _nvApplyFrame:frame];
    }
  }
};

class GpuSurfacePlugin final : public nv::apple::NativeViewComponent {
 public:
  explicit GpuSurfacePlugin(FrameStore *store)
      : state_(std::make_shared<PluginSharedState>()) {
    FrameStore *resolved = (store != nullptr) ? store : &FrameStore::shared();
    state_->store = resolved->weak_ref();
    std::weak_ptr<PluginSharedState> weak_state = state_;
    observer_id_ = state_->store.add_observer([weak_state](uint32_t surface_id) {
      dispatch_async(dispatch_get_main_queue(), ^{
        if (const auto strong = weak_state.lock()) {
          strong->refresh_surface(surface_id);
        }
      });
    });
  }

  ~GpuSurfacePlugin() override {
    if (state_ && observer_id_ != 0u) {
      state_->store.remove_observer(observer_id_);
      observer_id_ = 0u;
    }
    clear();
  }

  uint64_t table_key() const noexcept override { return NV_TABLE_GPU_SURFACE_KEY; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NV_TABLE_GPU_SURFACE_DESC);
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    (void)ctx;
    return [[NvAppleGpuSurfaceView alloc] initWithFrame:CGRectZero];
  }

  void update_view(NvPlatformView *_Nonnull view,
                   const nv::apple::TablePluginContext &ctx) override {
    if (![view isKindOfClass:[NvAppleGpuSurfaceView class]]) return;
    auto *surfView = (NvAppleGpuSurfaceView *)view;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    if (!row.present()) {
      [surfView nvClearFrame];
      surfView.nvSurfaceId = 0u;
      state_->nodes.erase(ctx.node_id);
      return;
    }

    const uint32_t surface_id = row.bits(NV_TABLE_GPU_SURFACE_SURFACE_ID);
    const uint32_t frame_rev = row.bits(NV_TABLE_GPU_SURFACE_FRAME_REV);
    NodeBinding &binding = state_->nodes[ctx.node_id];
    const bool surface_changed = (binding.surface_id != surface_id);
    binding.view = surfView;
    binding.surface_id = surface_id;
    binding.frame_rev = frame_rev;
    surfView.nvSurfaceId = surface_id;

    const auto frame = (surface_id != 0u) ? state_->store.latest(surface_id) : nullptr;
    if (surface_changed || binding.last_frame_ptr != frame.get()) {
      binding.last_frame_ptr = frame.get();
      [surfView _nvApplyFrame:frame];
    }
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    if ([view isKindOfClass:[NvAppleGpuSurfaceView class]]) {
      auto *surfView = (NvAppleGpuSurfaceView *)view;
      [surfView nvClearFrame];
      surfView.nvSurfaceId = 0u;
    }
    state_->nodes.erase(node_id);
  }

  void clear() noexcept override {
    if (!state_) return;
    for (auto &[_, binding] : state_->nodes) {
      if (NvAppleGpuSurfaceView *view = binding.view) {
        [view nvClearFrame];
      }
    }
    state_->nodes.clear();
  }

 private:
  nv::host::BoundTable table_;
  std::shared_ptr<PluginSharedState> state_;
  uint64_t observer_id_ = 0u;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_gpu_surface_plugin(FrameStore *store) {
  return std::make_shared<GpuSurfacePlugin>(store);
}

}  // namespace nv::gpu_canvas::apple

#import "nv/lottie/apple/core.h"

#include <nv/lottie/evaluator.hpp>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstring>
#include <memory>
#include <vector>

#if TARGET_OS_OSX
#import <CoreVideo/CoreVideo.h>
#endif

namespace {

using namespace nv::lottie_cxx;

void build_cg_path(CGContextRef ctx, std::span<const PathCmd> pcmds) {
  CGContextBeginPath(ctx);
  for (const auto &pc : pcmds) {
    if (pc.kind == PathCmdKind::MoveTo) CGContextMoveToPoint(ctx, pc.x1, pc.y1);
    else if (pc.kind == PathCmdKind::LineTo) CGContextAddLineToPoint(ctx, pc.x1, pc.y1);
    else if (pc.kind == PathCmdKind::CubicTo) CGContextAddCurveToPoint(ctx, pc.x1, pc.y1, pc.x2, pc.y2, pc.x3, pc.y3);
    else CGContextClosePath(ctx);
  }
}

void apply_cg_stroke(CGContextRef ctx, const DrawCommand &cmd, std::span<const float> dashes) {
  CGContextSetLineWidth(ctx, cmd.stroke_width);
  CGContextSetLineCap(ctx, cmd.cap == 0u ? kCGLineCapButt : (cmd.cap == 2u ? kCGLineCapSquare : kCGLineCapRound));
  CGContextSetLineJoin(ctx, cmd.join == 0u ? kCGLineJoinMiter : (cmd.join == 2u ? kCGLineJoinBevel : kCGLineJoinRound));
  CGContextSetMiterLimit(ctx, cmd.miter_limit);
  if (!dashes.empty()) {
    CGFloat buf[NV_LOTTIE_MAX_DASH_ITEMS * 2u];
    const size_t n = std::min<size_t>(dashes.size(), NV_LOTTIE_MAX_DASH_ITEMS * 2u);
    for (size_t i = 0; i < n; ++i) buf[i] = static_cast<CGFloat>(dashes[i]);
    CGContextSetLineDash(ctx, cmd.dash_offset, buf, n);
  } else {
    CGContextSetLineDash(ctx, 0.0, nullptr, 0);
  }
}

void draw_cg_gradient(CGContextRef ctx, const DrawCommand &cmd, std::span<const GradientStop> stops) {
  if (stops.empty()) return;
  static CGColorSpaceRef srgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  CGFloat comps[NV_LOTTIE_MAX_GRADIENT_STOPS * 4u], locs[NV_LOTTIE_MAX_GRADIENT_STOPS];
  const size_t n = std::min<size_t>(stops.size(), NV_LOTTIE_MAX_GRADIENT_STOPS);
  for (size_t i = 0; i < n; ++i) {
    locs[i] = stops[i].offset;
    comps[i * 4u + 0u] = stops[i].r / 255.0; comps[i * 4u + 1u] = stops[i].g / 255.0;
    comps[i * 4u + 2u] = stops[i].b / 255.0; comps[i * 4u + 3u] = stops[i].a / 255.0;
  }
  CGGradientRef grad = CGGradientCreateWithColorComponents(srgb, comps, locs, n);
  if (!grad) return;
  const CGGradientDrawingOptions opts = kCGGradientDrawsBeforeStartLocation | kCGGradientDrawsAfterEndLocation;
  if (cmd.radial) {
    const CGFloat r = std::max<CGFloat>(std::hypot(cmd.grad_ex - cmd.grad_sx, cmd.grad_ey - cmd.grad_sy), 1e-4);
    CGContextDrawRadialGradient(ctx, grad, CGPointMake(cmd.grad_fx, cmd.grad_fy), 0.0,
                                CGPointMake(cmd.grad_sx, cmd.grad_sy), r, opts);
  } else {
    const CGFloat ex = std::hypot(cmd.grad_ex - cmd.grad_sx, cmd.grad_ey - cmd.grad_sy) <= 1e-4
                           ? cmd.grad_sx + 1.0 : cmd.grad_ex;
    CGContextDrawLinearGradient(ctx, grad, CGPointMake(cmd.grad_sx, cmd.grad_sy), CGPointMake(ex, cmd.grad_ey), opts);
  }
  CGGradientRelease(grad);
}

void draw_evaluator_to_cg(CGContextRef ctx, CGRect bounds, const LottieHeader &hdr,
                          const LottieEvaluator &eval, uint32_t fit_mode) {
  if (!ctx || bounds.size.width <= 0.0 || bounds.size.height <= 0.0) return;
  const auto cmds = eval.commands();
  if (cmds.empty()) return;

  const auto xf = compute_fit_transform(hdr.width, hdr.height, static_cast<float>(bounds.size.width),
                                        static_cast<float>(bounds.size.height), fit_mode);
  CGContextSaveGState(ctx);
  CGContextClipToRect(ctx, bounds);
  CGContextTranslateCTM(ctx, bounds.origin.x, bounds.origin.y);
  CGContextConcatCTM(ctx, CGAffineTransformMake(xf.a, xf.b, xf.c, xf.d, xf.tx, xf.ty));

  size_t open_mattes = 0u;
  for (const auto &cmd : cmds) {
    if (cmd.paint_kind == DrawPaintKind::BeginMatteLayer) {
      CGContextBeginTransparencyLayer(ctx, nullptr); ++open_mattes; continue;
    }
    if (cmd.paint_kind == DrawPaintKind::BeginMatteMask) {
      CGContextSaveGState(ctx);
      CGContextSetBlendMode(ctx, cmd.matte_inverted ? kCGBlendModeDestinationOut : kCGBlendModeDestinationIn);
      CGContextBeginTransparencyLayer(ctx, nullptr); ++open_mattes; continue;
    }
    if (cmd.paint_kind == DrawPaintKind::EndMatteLayer) {
      if (open_mattes >= 2u) {
        CGContextEndTransparencyLayer(ctx); CGContextRestoreGState(ctx);
        CGContextEndTransparencyLayer(ctx); open_mattes -= 2u;
      }
      continue;
    }
    const auto pcmds = eval.path_cmds_for(cmd);
    if (pcmds.empty()) continue;

    if (cmd.paint_kind == DrawPaintKind::Fill) {
      build_cg_path(ctx, pcmds);
      CGContextSetRGBFillColor(ctx, cmd.r / 255.0, cmd.g / 255.0, cmd.b / 255.0, cmd.a / 255.0);
      if (cmd.even_odd) CGContextEOFillPath(ctx); else CGContextFillPath(ctx);
    } else if (cmd.paint_kind == DrawPaintKind::Stroke) {
      build_cg_path(ctx, pcmds);
      CGContextSetRGBStrokeColor(ctx, cmd.r / 255.0, cmd.g / 255.0, cmd.b / 255.0, cmd.a / 255.0);
      apply_cg_stroke(ctx, cmd, eval.dashes_for(cmd));
      CGContextStrokePath(ctx);
    } else if (const auto stops = eval.gradient_stops_for(cmd); !stops.empty()) {
      CGContextSaveGState(ctx);
      if (cmd.paint_kind == DrawPaintKind::GradientStroke) {
        apply_cg_stroke(ctx, cmd, eval.dashes_for(cmd));
        build_cg_path(ctx, pcmds);
        CGContextReplacePathWithStrokedPath(ctx);
        if (!CGContextIsPathEmpty(ctx)) {
          CGContextClip(ctx);
          draw_cg_gradient(ctx, cmd, stops);
        }
      } else {
        build_cg_path(ctx, pcmds);
        if (!CGContextIsPathEmpty(ctx)) {
          if (cmd.even_odd) CGContextEOClip(ctx); else CGContextClip(ctx);
          draw_cg_gradient(ctx, cmd, stops);
        }
      }
      CGContextRestoreGState(ctx);
    }
  }
  while (open_mattes > 0u) {
    CGContextEndTransparencyLayer(ctx);
    if ((open_mattes & 1u) == 0u) CGContextRestoreGState(ctx);
    --open_mattes;
  }
  CGContextRestoreGState(ctx);
}

bool decode_words(const uint8_t *bytes, size_t byte_len, std::vector<uint32_t> &out_words, LottieHeader &out_hdr) {
  if (!bytes || byte_len < NV_LOTTIE_HEADER_WORDS * 4u || (byte_len & 3u) != 0u) return false;
  out_words.resize(byte_len / 4u);
  std::memcpy(out_words.data(), bytes, byte_len);
  return parse_header(out_words, out_hdr);
}

bool decode_slots(const uint8_t *bytes, size_t byte_len, std::vector<uint32_t> &out_words,
                  LottieSlotOverridesView &out_view) {
  out_words.clear();
  out_view = LottieSlotOverridesView{};
  if (!bytes || byte_len < NV_LOTTIE_SLOTS_HEADER_WORDS * 4u || (byte_len & 3u) != 0u) return false;
  out_words.resize(byte_len / 4u);
  std::memcpy(out_words.data(), bytes, byte_len);
  if (!LottieSlotOverridesView::parse(out_words, out_view)) { out_words.clear(); return false; }
  return true;
}

#if !TARGET_OS_WATCH
bool system_reduced_motion() {
#if TARGET_OS_OSX
  return NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion ? true : false;
#else
  return UIAccessibilityIsReduceMotionEnabled() ? true : false;
#endif
}
#endif

}  // namespace

extern "C" bool nv_apple_cg_lottie_render_frame(CGContextRef ctx, CGRect bounds, const uint8_t *bytes,
                                                size_t byte_len, const uint8_t *slots_bytes,
                                                size_t slots_byte_len, float frame, uint32_t fit_mode,
                                                bool has_primary_color, uint32_t primary_color,
                                                bool mirror_x) {
  std::vector<uint32_t> words, slot_words;
  LottieHeader hdr{};
  if (!decode_words(bytes, byte_len, words, hdr)) return false;
  LottieEvalOptions opts{};
  (void)decode_slots(slots_bytes, slots_byte_len, slot_words, opts.slots);
  opts.has_primary_color = has_primary_color;
  opts.primary_color = primary_color;
  opts.mirror_x = mirror_x;
  LottieEvaluator eval;
  eval.evaluate_frame(words, hdr, frame, opts);
  draw_evaluator_to_cg(ctx, bounds, hdr, eval, fit_mode);
  return true;
}

extern "C" bool nv_apple_lottie_header_info(const uint8_t *bytes, size_t byte_len, float *out_width,
                                            float *out_height, float *out_fps, float *out_in_frame,
                                            float *out_out_frame) {
  std::vector<uint32_t> words;
  LottieHeader hdr{};
  if (!decode_words(bytes, byte_len, words, hdr)) return false;
  if (out_width) *out_width = hdr.width;
  if (out_height) *out_height = hdr.height;
  if (out_fps) *out_fps = hdr.fps;
  if (out_in_frame) *out_in_frame = hdr.in_frame;
  if (out_out_frame) *out_out_frame = hdr.out_frame;
  return true;
}

#if !TARGET_OS_WATCH

#if TARGET_OS_OSX
struct NvMacDisplayLinkBox { __weak NvAppleLottieView *view = nil; std::atomic<bool> alive{true}; };
#endif

@interface NvAppleLottieView () {
  std::vector<uint32_t> _words, _slotsWords;
  LottieHeader _header;
  LottieConfig _config;
  LottieEvalOptions _evalOpts;
  LottiePlaybackState _playback;
  LottieEvaluator _evaluator;
  CFTimeInterval _lastTickTime;
  BOOL _hasAsset, _hasLastTick, _displayLinkActive, _usingReducedMotion;
  float _currentFrame;
#if TARGET_OS_OSX
  CADisplayLink *_caDisplayLink API_AVAILABLE(macos(14.0));
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
  CVDisplayLinkRef _cvDisplayLink;
#pragma clang diagnostic pop
  std::shared_ptr<NvMacDisplayLinkBox> _cvBox;
  std::shared_ptr<NvMacDisplayLinkBox> *_cvHeapBox;
  NSTimer *_fallbackTimer;
#else
  CADisplayLink *_caDisplayLink;
#endif
}
- (void)_onDisplayTick;
@end

#if TARGET_OS_OSX
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
static CVReturn nv_mac_display_link_cb(CVDisplayLinkRef, const CVTimeStamp *, const CVTimeStamp *,
                                       CVOptionFlags, CVOptionFlags *, void *ctx) {
  auto *raw = static_cast<std::shared_ptr<NvMacDisplayLinkBox> *>(ctx);
  if (!raw || !(*raw) || !(*raw)->alive.load(std::memory_order_acquire)) return kCVReturnSuccess;
  std::shared_ptr<NvMacDisplayLinkBox> box = *raw;
  dispatch_async(dispatch_get_main_queue(), ^{
    if (box->alive.load(std::memory_order_acquire)) { if (NvAppleLottieView *v = box->view) [v _onDisplayTick]; }
  });
  return kCVReturnSuccess;
}
#pragma clang diagnostic pop
#endif

@implementation NvAppleLottieView

- (float)nvCurrentFrame { return _currentFrame; }
- (BOOL)nvDisplayLinkActive { return _displayLinkActive; }
- (BOOL)nvUsingReducedMotion { return _usingReducedMotion; }

#if TARGET_OS_OSX
- (BOOL)isFlipped { return YES; }
#endif

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame]) != nil) {
    _hasAsset = _hasLastTick = _displayLinkActive = _usingReducedMotion = NO;
    _currentFrame = 0.0f;
#if TARGET_OS_OSX
    self.wantsLayer = YES;
    self.layer.backgroundColor = CGColorGetConstantColor(kCGColorClear);
#else
    self.opaque = NO; self.backgroundColor = UIColor.clearColor;
    self.contentMode = UIViewContentModeRedraw; self.userInteractionEnabled = NO;
#endif
  }
  return self;
}

- (void)dealloc { [self stopDisplayLink]; }

#if TARGET_OS_OSX
- (void)viewDidMoveToWindow { [super viewDidMoveToWindow]; if (!self.window) [self stopDisplayLink]; else [self _syncDisplayLink]; }
#else
- (void)didMoveToWindow { [super didMoveToWindow]; if (!self.window) [self stopDisplayLink]; else [self _syncDisplayLink]; }
#endif

- (void)applyLottieParams:(NvAppleLottieParams)params assetData:(nullable NSData *)assetData slotsData:(nullable NSData *)slotsData {
  _config.playing = params.playing; _config.loop_mode = params.loop_mode;
  _config.fit = params.fit; _config.flags = params.flags; _config.speed = params.speed;
  _config.progress = params.progress; _config.start_frame = params.start_frame;
  _config.end_frame = params.end_frame; _config.reduced_motion_frame = params.reduced_motion_frame;
  _config.play_seq = params.play_seq;
  if (system_reduced_motion()) _config.flags |= NV_LOTTIE_FLAG_REDUCED_MOTION;
  _usingReducedMotion = _config.reduced_motion() ? YES : NO;

  _evalOpts = LottieEvalOptions{};
  if (slotsData != nil && slotsData.length > 0u) {
    (void)decode_slots(static_cast<const uint8_t *>(slotsData.bytes), slotsData.length, _slotsWords, _evalOpts.slots);
  } else {
    _slotsWords.clear();
  }
  _evalOpts.has_primary_color = params.has_primary_color;
  _evalOpts.primary_color = params.primary_color;
  _evalOpts.mirror_x = params.mirror_x;

#if TARGET_OS_OSX
  self.alphaValue = params.base_opacity; self.hidden = !params.visible;
#else
  self.alpha = params.base_opacity; self.hidden = !params.visible;
#endif

  if (assetData != nil && assetData.length >= NV_LOTTIE_HEADER_WORDS * 4u && (assetData.length & 3u) == 0u) {
    const auto *raw = static_cast<const uint8_t *>(assetData.bytes);
    bool same = false;
    if (_hasAsset && assetData.length == _words.size() * 4u) {
      uint32_t pfx[4]; std::memcpy(pfx, raw, sizeof(pfx));
      const uint64_t h = static_cast<uint64_t>(pfx[2]) | (static_cast<uint64_t>(pfx[3]) << 32);
      same = (pfx[0] == NV_LOTTIE_ASSET_MAGIC && pfx[1] == NV_LOTTIE_ASSET_VERSION && h == _header.content_hash);
    }
    if (!same) {
      LottieHeader hdr{}; std::vector<uint32_t> next;
      if (decode_words(raw, assetData.length, next, hdr) &&
          (!_hasAsset || hdr.content_hash != _header.content_hash || next.size() != _words.size())) {
        _words = std::move(next); _header = hdr; _hasAsset = YES;
      }
    }
  } else if (assetData == nil) {
    _words.clear(); _hasAsset = NO;
  }

  if (_hasAsset) {
    const auto step = _playback.step(_config, _header, 0.0f);
    _currentFrame = step.frame;
    _evaluator.evaluate_frame(_words, _header, step.frame, _evalOpts);
    if (!step.active) _hasLastTick = NO;
    [self _requestRedraw];
  }
  [self _syncDisplayLink];
}

- (void)stepForTestingDeltaSeconds:(float)dtSeconds {
  if (!_hasAsset) return;
  const auto step = _playback.step(_config, _header, dtSeconds);
  _currentFrame = step.frame;
  _evaluator.evaluate_frame(_words, _header, step.frame, _evalOpts);
  if (!step.active) [self stopDisplayLink];
  if (step.completed && self.nvOnComplete != nil) self.nvOnComplete();
  [self _requestRedraw];
}

- (void)_requestRedraw {
#if TARGET_OS_OSX
  [self setNeedsDisplay:YES];
#else
  [self setNeedsDisplay];
#endif
}

- (void)_onDisplayTick {
  if (!_hasAsset) { [self stopDisplayLink]; return; }
  const CFTimeInterval now = CACurrentMediaTime();
  const float dt = (_hasLastTick && now >= _lastTickTime) ? static_cast<float>(now - _lastTickTime) : (1.0f / 60.0f);
  _lastTickTime = now; _hasLastTick = YES;
  const auto step = _playback.step(_config, _header, dt);
  _currentFrame = step.frame;
  _evaluator.evaluate_frame(_words, _header, step.frame, _evalOpts);
  [self _requestRedraw];
  if (!step.active) [self stopDisplayLink];
  if (step.completed && self.nvOnComplete != nil) self.nvOnComplete();
}

- (void)_syncDisplayLink {
  if (!(_hasAsset && !self.hidden && _playback.wants_tick(_config, _header) && self.window != nil)) {
    [self stopDisplayLink]; return;
  }
  if (_displayLinkActive) return;
  _hasLastTick = NO;
#if TARGET_OS_OSX
  if (@available(macOS 14.0, *)) {
    if (CADisplayLink *ca = [self displayLinkWithTarget:self selector:@selector(_onDisplayTick)]) {
      [ca addToRunLoop:[NSRunLoop mainRunLoop] forMode:NSRunLoopCommonModes];
      _caDisplayLink = ca; _displayLinkActive = YES; return;
    }
  }
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
  CVDisplayLinkRef link = nullptr;
  if (CVDisplayLinkCreateWithActiveCGDisplays(&link) == kCVReturnSuccess && link) {
    _cvBox = std::make_shared<NvMacDisplayLinkBox>(); _cvBox->view = self;
    _cvBox->alive.store(true, std::memory_order_release);
    auto *heapBox = new std::shared_ptr<NvMacDisplayLinkBox>(_cvBox);
    if (CVDisplayLinkSetOutputCallback(link, nv_mac_display_link_cb, heapBox) == kCVReturnSuccess &&
        CVDisplayLinkStart(link) == kCVReturnSuccess) {
      _cvDisplayLink = link; _cvHeapBox = heapBox; _displayLinkActive = YES; return;
    }
    delete heapBox; CVDisplayLinkRelease(link); _cvBox.reset();
  }
#pragma clang diagnostic pop
  __weak NvAppleLottieView *weakSelf = self;
  _fallbackTimer = [NSTimer scheduledTimerWithTimeInterval:(1.0 / 60.0) repeats:YES block:^(NSTimer *t) {
    if (NvAppleLottieView *s = weakSelf) [s _onDisplayTick]; else [t invalidate];
  }];
  [[NSRunLoop mainRunLoop] addTimer:_fallbackTimer forMode:NSRunLoopCommonModes];
  _displayLinkActive = YES;
#else
  _caDisplayLink = [CADisplayLink displayLinkWithTarget:self selector:@selector(_onDisplayTick)];
  [_caDisplayLink addToRunLoop:[NSRunLoop mainRunLoop] forMode:NSRunLoopCommonModes];
  _displayLinkActive = YES;
#endif
}

- (void)stopDisplayLink {
  _displayLinkActive = NO; _hasLastTick = NO;
#if TARGET_OS_OSX
  if (@available(macOS 14.0, *)) { if (_caDisplayLink) { [_caDisplayLink invalidate]; _caDisplayLink = nil; } }
  if (_cvBox) _cvBox->alive.store(false, std::memory_order_release);
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
  if (_cvDisplayLink) { CVDisplayLinkStop(_cvDisplayLink); CVDisplayLinkRelease(_cvDisplayLink); _cvDisplayLink = nullptr; }
#pragma clang diagnostic pop
  delete _cvHeapBox; _cvHeapBox = nullptr; _cvBox.reset();
  if (_fallbackTimer) { [_fallbackTimer invalidate]; _fallbackTimer = nil; }
#else
  if (_caDisplayLink) { [_caDisplayLink invalidate]; _caDisplayLink = nil; }
#endif
}

- (void)drawRect:(CGRect)dirtyRect {
  (void)dirtyRect;
  if (!_hasAsset) return;
#if TARGET_OS_OSX
  CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
#else
  CGContextRef ctx = UIGraphicsGetCurrentContext();
#endif
  if (ctx) draw_evaluator_to_cg(ctx, self.bounds, _header, _evaluator, _config.fit);
}

@end

#endif

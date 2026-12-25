#import "nv/lottie/apple/core.h"

#include <nv/lottie/evaluator.hpp>

#include <atomic>
#include <cmath>
#include <cstring>
#include <memory>
#include <vector>

#if TARGET_OS_OSX
#import <CoreVideo/CoreVideo.h>
#endif

namespace {

void draw_evaluator_to_cg(CGContextRef ctx,
                          CGRect bounds,
                          const nv::lottie_cxx::LottieHeader &hdr,
                          const nv::lottie_cxx::LottieEvaluator &eval,
                          uint32_t fit_mode) {
  if (ctx == nullptr || bounds.size.width <= 0.0 || bounds.size.height <= 0.0) return;
  const auto cmds = eval.commands();
  if (cmds.empty()) return;

  const auto xf = nv::lottie_cxx::compute_fit_transform(
      hdr.width, hdr.height, static_cast<float>(bounds.size.width),
      static_cast<float>(bounds.size.height), fit_mode);

  CGContextSaveGState(ctx);
  CGContextClipToRect(ctx, bounds);
  CGContextTranslateCTM(ctx, bounds.origin.x, bounds.origin.y);
  const CGAffineTransform mat = CGAffineTransformMake(xf.a, xf.b, xf.c, xf.d, xf.tx, xf.ty);
  CGContextConcatCTM(ctx, mat);

  for (const auto &cmd : cmds) {
    const auto pcmds = eval.path_cmds_for(cmd);
    if (pcmds.empty()) continue;

    CGContextBeginPath(ctx);
    for (const auto &pc : pcmds) {
      switch (pc.kind) {
        case nv::lottie_cxx::PathCmdKind::MoveTo:
          CGContextMoveToPoint(ctx, pc.x1, pc.y1);
          break;
        case nv::lottie_cxx::PathCmdKind::LineTo:
          CGContextAddLineToPoint(ctx, pc.x1, pc.y1);
          break;
        case nv::lottie_cxx::PathCmdKind::CubicTo:
          CGContextAddCurveToPoint(ctx, pc.x1, pc.y1, pc.x2, pc.y2, pc.x3, pc.y3);
          break;
        case nv::lottie_cxx::PathCmdKind::Close:
          CGContextClosePath(ctx);
          break;
      }
    }

    const CGFloat r = static_cast<CGFloat>(cmd.r) / 255.0;
    const CGFloat g = static_cast<CGFloat>(cmd.g) / 255.0;
    const CGFloat b = static_cast<CGFloat>(cmd.b) / 255.0;
    const CGFloat a = static_cast<CGFloat>(cmd.a) / 255.0;
    if (!cmd.is_stroke) {
      CGContextSetRGBFillColor(ctx, r, g, b, a);
      if (cmd.even_odd) {
        CGContextEOFillPath(ctx);
      } else {
        CGContextFillPath(ctx);
      }
    } else {
      CGContextSetRGBStrokeColor(ctx, r, g, b, a);
      CGContextSetLineWidth(ctx, cmd.stroke_width);
      CGLineCap cap = kCGLineCapRound;
      if (cmd.cap == 0u) cap = kCGLineCapButt;
      else if (cmd.cap == 2u) cap = kCGLineCapSquare;
      CGContextSetLineCap(ctx, cap);

      CGLineJoin join = kCGLineJoinRound;
      if (cmd.join == 0u) join = kCGLineJoinMiter;
      else if (cmd.join == 2u) join = kCGLineJoinBevel;
      CGContextSetLineJoin(ctx, join);
      CGContextSetMiterLimit(ctx, cmd.miter_limit);
      CGContextStrokePath(ctx);
    }
  }

  CGContextRestoreGState(ctx);
}

bool decode_words(const uint8_t *bytes,
                  size_t byte_len,
                  std::vector<uint32_t> &out_words,
                  nv::lottie_cxx::LottieHeader &out_hdr) {
  if (bytes == nullptr || byte_len < NV_LOTTIE_HEADER_WORDS * 4u || (byte_len & 3u) != 0u) {
    return false;
  }
  out_words.resize(byte_len / 4u);
  std::memcpy(out_words.data(), bytes, byte_len);
  return nv::lottie_cxx::parse_header(out_words, out_hdr);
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

extern "C" bool nv_apple_cg_lottie_render_frame(CGContextRef ctx,
                                                CGRect bounds,
                                                const uint8_t *bytes,
                                                size_t byte_len,
                                                float frame,
                                                uint32_t fit_mode) {
  std::vector<uint32_t> words;
  nv::lottie_cxx::LottieHeader hdr{};
  if (!decode_words(bytes, byte_len, words, hdr)) return false;
  nv::lottie_cxx::LottieEvaluator eval;
  eval.evaluate_frame(words, hdr, frame);
  draw_evaluator_to_cg(ctx, bounds, hdr, eval, fit_mode);
  return true;
}

extern "C" bool nv_apple_lottie_header_info(const uint8_t *bytes,
                                            size_t byte_len,
                                            float *out_width,
                                            float *out_height,
                                            float *out_fps,
                                            float *out_in_frame,
                                            float *out_out_frame) {
  std::vector<uint32_t> words;
  nv::lottie_cxx::LottieHeader hdr{};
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
struct NvMacDisplayLinkBox {
  __weak NvAppleLottieView *view = nil;
  std::atomic<bool> alive{true};
};
#endif

@interface NvAppleLottieView () {
  std::vector<uint32_t> _words;
  nv::lottie_cxx::LottieHeader _header;
  BOOL _hasAsset;
  nv::lottie_cxx::LottieConfig _config;
  nv::lottie_cxx::LottiePlaybackState _playback;
  nv::lottie_cxx::LottieEvaluator _evaluator;
  CFTimeInterval _lastTickTime;
  BOOL _hasLastTick;
  BOOL _displayLinkActive;
  BOOL _usingReducedMotion;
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
static CVReturn nv_mac_display_link_cb(CVDisplayLinkRef,
                                       const CVTimeStamp *,
                                       const CVTimeStamp *,
                                       CVOptionFlags,
                                       CVOptionFlags *,
                                       void *ctx) {
  auto *raw = static_cast<std::shared_ptr<NvMacDisplayLinkBox> *>(ctx);
  if (raw == nullptr || !(*raw) || !(*raw)->alive.load(std::memory_order_acquire)) {
    return kCVReturnSuccess;
  }
  std::shared_ptr<NvMacDisplayLinkBox> box = *raw;
  dispatch_async(dispatch_get_main_queue(), ^{
    if (!box->alive.load(std::memory_order_acquire)) return;
    NvAppleLottieView *view = box->view;
    if (view != nil) {
      [view _onDisplayTick];
    }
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
  self = [super initWithFrame:frame];
  if (self != nil) {
    _hasAsset = NO;
    _hasLastTick = NO;
    _displayLinkActive = NO;
    _usingReducedMotion = NO;
    _currentFrame = 0.0f;
#if TARGET_OS_OSX
    self.wantsLayer = YES;
    self.layer.backgroundColor = CGColorGetConstantColor(kCGColorClear);
#else
    self.opaque = NO;
    self.backgroundColor = UIColor.clearColor;
    self.contentMode = UIViewContentModeRedraw;
    self.userInteractionEnabled = NO;
#endif
  }
  return self;
}

- (void)dealloc {
  [self stopDisplayLink];
}

#if TARGET_OS_OSX
- (void)viewDidMoveToWindow {
  [super viewDidMoveToWindow];
  if (self.window == nil) {
    [self stopDisplayLink];
  } else {
    [self _syncDisplayLink];
  }
}
#else
- (void)didMoveToWindow {
  [super didMoveToWindow];
  if (self.window == nil) {
    [self stopDisplayLink];
  } else {
    [self _syncDisplayLink];
  }
}
#endif

- (void)applyLottieParams:(NvAppleLottieParams)params assetData:(nullable NSData *)assetData {
  _config.playing = params.playing;
  _config.loop_mode = params.loop_mode;
  _config.fit = params.fit;
  _config.flags = params.flags;
  _config.speed = params.speed;
  _config.progress = params.progress;
  _config.start_frame = params.start_frame;
  _config.end_frame = params.end_frame;
  _config.reduced_motion_frame = params.reduced_motion_frame;
  _config.play_seq = params.play_seq;

  if (!self.nvIgnoresSystemReducedMotionForTesting && system_reduced_motion()) {
    _config.flags |= NV_LOTTIE_FLAG_REDUCED_MOTION;
  }
  _usingReducedMotion = _config.reduced_motion() ? YES : NO;

#if TARGET_OS_OSX
  self.alphaValue = params.base_opacity;
  self.hidden = !params.visible;
#else
  self.alpha = params.base_opacity;
  self.hidden = !params.visible;
#endif

  if (assetData != nil && assetData.length >= NV_LOTTIE_HEADER_WORDS * 4u &&
      (assetData.length & 3u) == 0u) {
    const auto *rawBytes = static_cast<const uint8_t *>(assetData.bytes);
    bool sameAsset = false;
    if (_hasAsset && assetData.length == _words.size() * 4u) {
      uint32_t hdrPrefix[4];
      std::memcpy(hdrPrefix, rawBytes, sizeof(hdrPrefix));
      const uint64_t incomingHash =
          static_cast<uint64_t>(hdrPrefix[2]) | (static_cast<uint64_t>(hdrPrefix[3]) << 32);
      if (hdrPrefix[0] == NV_LOTTIE_ASSET_MAGIC &&
          hdrPrefix[1] == NV_LOTTIE_ASSET_VERSION &&
          incomingHash == _header.content_hash) {
        sameAsset = true;
      }
    }
    if (!sameAsset) {
      nv::lottie_cxx::LottieHeader hdr{};
      std::vector<uint32_t> next_words;
      if (decode_words(rawBytes, assetData.length, next_words, hdr)) {
        if (!_hasAsset || hdr.content_hash != _header.content_hash || next_words.size() != _words.size()) {
          _words = std::move(next_words);
          _header = hdr;
          _hasAsset = YES;
        }
      }
    }
  } else if (assetData == nil) {
    _words.clear();
    _hasAsset = NO;
  }

  if (_hasAsset) {
    const auto step = _playback.step(_config, _header, 0.0f);
    _currentFrame = step.frame;
    _evaluator.evaluate_frame(_words, _header, step.frame);
    if (!step.active) {
      _hasLastTick = NO;
    }
    [self _requestRedraw];
  }
  [self _syncDisplayLink];
}

- (void)stepForTestingDeltaSeconds:(float)dtSeconds {
  if (!_hasAsset) return;
  const auto step = _playback.step(_config, _header, dtSeconds);
  _currentFrame = step.frame;
  _evaluator.evaluate_frame(_words, _header, step.frame);
  if (!step.active) {
    [self stopDisplayLink];
  }
  if (step.completed) {
    void (^onComplete)(void) = self.nvOnComplete;
    if (onComplete != nil) {
      onComplete();
    }
  }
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
  if (!_hasAsset) {
    [self stopDisplayLink];
    return;
  }
  const CFTimeInterval now = CACurrentMediaTime();
  float dt = 1.0f / 60.0f;
  if (_hasLastTick && now >= _lastTickTime) {
    dt = static_cast<float>(now - _lastTickTime);
  }
  _lastTickTime = now;
  _hasLastTick = YES;

  const auto step = _playback.step(_config, _header, dt);
  _currentFrame = step.frame;
  _evaluator.evaluate_frame(_words, _header, step.frame);
  [self _requestRedraw];

  if (!step.active) {
    [self stopDisplayLink];
  }
  if (step.completed) {
    void (^onComplete)(void) = self.nvOnComplete;
    if (onComplete != nil) {
      onComplete();
    }
  }
}

- (void)_syncDisplayLink {
  const bool shouldRun =
      _hasAsset && !self.hidden && _playback.wants_tick(_config, _header) && (self.window != nil);
  if (!shouldRun) {
    [self stopDisplayLink];
    return;
  }
  if (_displayLinkActive) return;

  _hasLastTick = NO;
#if TARGET_OS_OSX
  if (@available(macOS 14.0, *)) {
    CADisplayLink *caLink = [self displayLinkWithTarget:self selector:@selector(_onDisplayTick)];
    if (caLink != nil) {
      [caLink addToRunLoop:[NSRunLoop mainRunLoop] forMode:NSRunLoopCommonModes];
      _caDisplayLink = caLink;
      _displayLinkActive = YES;
      return;
    }
  }
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
  CVDisplayLinkRef link = nullptr;
  if (CVDisplayLinkCreateWithActiveCGDisplays(&link) == kCVReturnSuccess && link != nullptr) {
    _cvBox = std::make_shared<NvMacDisplayLinkBox>();
    _cvBox->view = self;
    _cvBox->alive.store(true, std::memory_order_release);
    auto *heapBox = new std::shared_ptr<NvMacDisplayLinkBox>(_cvBox);
    if (CVDisplayLinkSetOutputCallback(link, nv_mac_display_link_cb, heapBox) == kCVReturnSuccess &&
        CVDisplayLinkStart(link) == kCVReturnSuccess) {
      _cvDisplayLink = link;
      _cvHeapBox = heapBox;
      _displayLinkActive = YES;
      return;
    }
    delete heapBox;
    CVDisplayLinkRelease(link);
    _cvBox.reset();
  }
#pragma clang diagnostic pop
  // Headless / CI fallback timer (stopped immediately at rest).
  __weak NvAppleLottieView *weakSelf = self;
  _fallbackTimer = [NSTimer scheduledTimerWithTimeInterval:(1.0 / 60.0)
                                                   repeats:YES
                                                     block:^(NSTimer *timer) {
                                                       NvAppleLottieView *strong = weakSelf;
                                                       if (strong == nil) {
                                                         [timer invalidate];
                                                         return;
                                                       }
                                                       [strong _onDisplayTick];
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
  _displayLinkActive = NO;
  _hasLastTick = NO;
#if TARGET_OS_OSX
  if (@available(macOS 14.0, *)) {
    if (_caDisplayLink != nil) {
      [_caDisplayLink invalidate];
      _caDisplayLink = nil;
    }
  }
  if (_cvBox) {
    _cvBox->alive.store(false, std::memory_order_release);
  }
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
  if (_cvDisplayLink != nullptr) {
    CVDisplayLinkStop(_cvDisplayLink);
    CVDisplayLinkRelease(_cvDisplayLink);
    _cvDisplayLink = nullptr;
  }
#pragma clang diagnostic pop
  if (_cvHeapBox != nullptr) {
    delete _cvHeapBox;
    _cvHeapBox = nullptr;
  }
  _cvBox.reset();
  if (_fallbackTimer != nil) {
    [_fallbackTimer invalidate];
    _fallbackTimer = nil;
  }
#else
  if (_caDisplayLink != nil) {
    [_caDisplayLink invalidate];
    _caDisplayLink = nil;
  }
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
  if (ctx == nullptr) return;
  draw_evaluator_to_cg(ctx, self.bounds, _header, _evaluator, _config.fit);
}

@end

#endif

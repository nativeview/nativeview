#import "internal.h"

#if TARGET_OS_OSX
// NSDockTile caches its pixels. Drive redraws only while the indeterminate bar is visible.
@interface NvAsDockIndicator : NSProgressIndicator
@property(nonatomic, strong) NSColor* fillColor;
@end

@implementation NvAsDockIndicator
- (void)drawRect:(NSRect)dirty {
  (void)dirty;
  NSRect track = self.bounds;
  CGFloat radius = NSHeight(track) / 2;
  NSBezierPath* clip = [NSBezierPath bezierPathWithRoundedRect:track xRadius:radius yRadius:radius];
  [NSColor.windowBackgroundColor setFill];
  [clip fill];
  [clip addClip];
  [NSColor.separatorColor setFill];
  [clip fill];
  CGFloat width = NSWidth(track);
  if (self.indeterminate) {
    track.size.width = width / 3;
    CGFloat phase = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion
        ? 0.5 : 0.5 - 0.5 * cos(CACurrentMediaTime() * M_PI);
    track.origin.x = (width - track.size.width) * phase;
  } else {
    track.size.width *= self.doubleValue / self.maxValue;
    if (self.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionRightToLeft)
      track.origin.x = width - track.size.width;
  }
  [self.fillColor setFill];
  NSRectFill(track);
}
@end

@interface NvAsDockOverlay : NSView
@property(nonatomic, strong) NSView* previous;
@property(nonatomic) NSRect previousFrame;
@property(nonatomic, strong) NvAsDockIndicator* indicator;
@property(nonatomic, strong) NSTimer* timer;
@end

@implementation NvAsDockOverlay
- (void)dealloc { [_timer invalidate]; }
@end

static void removeOverlay(NvAsAppleCoreState* state) {
  NvAsDockOverlay* overlay = state->progressOverlay;
  if (!overlay) return;
  state->progressOverlay = nil;
  [overlay.timer invalidate];
  NSDockTile* tile = NSApp.dockTile;
  if (tile.contentView == overlay) {
    [overlay.previous removeFromSuperview];
    overlay.previous.frame = overlay.previousFrame;
    tile.contentView = overlay.previous;
    [tile display];
  }
}

void nv_as_apple_clear_overlay(NvAsAppleCoreState* state) {
  if (NSThread.isMainThread) removeOverlay(state);
  else dispatch_async(dispatch_get_main_queue(), ^{ removeOverlay(state); });
}

static void updateOverlay(NvAsAppleCoreState* state, BOOL busy, BOOL failed, BOOL paused, uint8_t percent) {
  NSDockTile* tile = NSApplication.sharedApplication.dockTile;
  NvAsDockOverlay* overlay = state->progressOverlay;
  if (!overlay || tile.contentView != overlay) {
    [overlay.timer invalidate];
    overlay = [[NvAsDockOverlay alloc] initWithFrame:NSMakeRect(0, 0, tile.size.width, tile.size.height)];
    overlay.previous = tile.contentView;
    overlay.previousFrame = overlay.previous.frame;
    NSView* icon = overlay.previous ?: [NSImageView imageViewWithImage:NSApp.applicationIconImage];
    icon.frame = overlay.bounds;
    [overlay addSubview:icon];
    CGFloat height = tile.size.height / 10;
    overlay.indicator = [[NvAsDockIndicator alloc] initWithFrame:
        NSMakeRect(height, height, tile.size.width - 2 * height, height)];
    overlay.indicator.style = NSProgressIndicatorStyleBar;
    overlay.indicator.minValue = 0;
    overlay.indicator.maxValue = 100;
    [overlay addSubview:overlay.indicator];
    state->progressOverlay = overlay;
    tile.contentView = overlay;
  }
  NvAsDockIndicator* bar = overlay.indicator;
  bar.indeterminate = busy;
  bar.doubleValue = MIN(percent, 100);
  bar.fillColor = failed ? NSColor.systemRedColor : paused ? NSColor.systemOrangeColor : NSColor.controlAccentColor;
  bar.accessibilityLabel = failed ? @"Error" : paused ? @"Paused" : @"Progress";
  if (!busy || NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion) {
    [overlay.timer invalidate];
    overlay.timer = nil;
  } else if (!overlay.timer) {
    __weak NvAsDockOverlay* weakOverlay = overlay;
    overlay.timer = [NSTimer timerWithTimeInterval:1.0 / 24 repeats:YES block:^(NSTimer* timer) {
      NvAsDockOverlay* current = weakOverlay;
      if (!current || NSApp.dockTile.contentView != current) { [timer invalidate]; return; }
      [NSApp.dockTile display];
    }];
    [NSRunLoop.mainRunLoop addTimer:overlay.timer forMode:NSRunLoopCommonModes];
  }
  [tile display];
}

static void applyLatest(NvAsAppleCoreState* state, BOOL queued) {
  pthread_mutex_lock(&state->mu);
  if (queued) state->progressScheduled = NO;
  const BOOL apply = state->alive && state->progressDirty;
  state->progressDirty = NO;
  const BOOL visible = state->progressVisible, busy = state->progressBusy;
  const BOOL failed = state->progressFailed, paused = state->progressPaused;
  const uint8_t percent = state->progressPercent;
  pthread_mutex_unlock(&state->mu);
  if (!apply) return;
  if (visible) updateOverlay(state, busy, failed, paused, percent);
  else removeOverlay(state);
}
#endif

void nv_as_apple_set_progress(NativeViewAsAppleCore* core, uint8_t visible, uint8_t busy,
                              uint8_t failed, uint8_t paused, uint8_t percent) {
#if TARGET_OS_OSX
  NvAsAppleCoreState* state = nv_as_state(core);
  if (!state) return;
  const BOOL onMain = NSThread.isMainThread;
  pthread_mutex_lock(&state->mu);
  if (!state->alive) {
    pthread_mutex_unlock(&state->mu);
    return;
  }
  state->progressVisible = visible;
  state->progressBusy = busy;
  state->progressFailed = failed;
  state->progressPaused = paused;
  state->progressPercent = percent;
  state->progressDirty = YES;
  const BOOL schedule = !onMain && !state->progressScheduled;
  if (schedule) state->progressScheduled = YES;
  pthread_mutex_unlock(&state->mu);

  // A main-thread update may consume a queued worker update. Keep the queue slot
  // reserved until its block actually runs so rapid updates need only one block.
  if (onMain) applyLatest(state, NO);
  else if (schedule) dispatch_async(dispatch_get_main_queue(), ^{ applyLatest(state, YES); });
#else
  (void)core; (void)visible; (void)busy; (void)failed; (void)paused; (void)percent;
#endif
}

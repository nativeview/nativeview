#import "Internal.hpp"

#if TARGET_OS_OSX

@implementation NvMacMenuScrubber {
  __weak NvAppleComponentHost *_host;
  uint32_t (^_nodeAtScreenPoint)(NSPoint);
  BOOL (^_driveControlAtScreenPoint)(NSPoint, NvInteractionEvent);
  NSTimer *_timer;
  NSUInteger _button;
  NSPoint _scrubOrigin;
  BOOL _scrubEngaged;
}

- (void)dealloc { [_timer invalidate]; }

- (void)beginWithHost:(nullable NvAppleComponentHost *)host
    nodeAtScreenPoint:(uint32_t (^)(NSPoint))nodeAtScreenPoint
    driveControlAtScreenPoint:(BOOL (^ _Nullable)(NSPoint, NvInteractionEvent))driveControlAtScreenPoint {
  [self cancel];
  _button = NSEvent.pressedMouseButtons;
  if (_button == 0u || host == nil) return;
  _host = host;
  _nodeAtScreenPoint = [nodeAtScreenPoint copy];
  _driveControlAtScreenPoint = [driveControlAtScreenPoint copy];
  _scrubOrigin = NSEvent.mouseLocation;
  _scrubEngaged = NO;
  __weak NvMacMenuScrubber *weakSelf = self;
  const NSInteger fps = MAX(NSScreen.mainScreen.maximumFramesPerSecond, static_cast<NSInteger>(60));
  _timer = [NSTimer timerWithTimeInterval:1.0 / static_cast<NSTimeInterval>(fps) repeats:YES block:^(NSTimer *) {
    [weakSelf sample];
  }];
  [NSRunLoop.mainRunLoop addTimer:_timer forMode:NSRunLoopCommonModes];
  [NSRunLoop.mainRunLoop addTimer:_timer forMode:NSEventTrackingRunLoopMode];
  [self _send:NV_INTERACTION_EVENT_POINTER_DOWN];
}

/// Samples while the button is down (targets may move under a resting cursor); its release ends.
- (void)sample {
  if (_timer == nil) return;
  const NSUInteger pressed = NSEvent.pressedMouseButtons;
  if ((pressed & ~_button) != 0u) {
    [self cancel];
  } else if (pressed == _button) {
    [self _send:NV_INTERACTION_EVENT_POINTER_MOVE];
  } else {
    [self _finish:NV_INTERACTION_EVENT_POINTER_UP];
  }
}

- (void)menuClosed {
  if (_timer == nil) return;
  const bool released = (NSEvent.pressedMouseButtons & _button) != _button;
  [self _finish:released ? NV_INTERACTION_EVENT_POINTER_UP : NV_INTERACTION_EVENT_POINTER_CANCEL];
}

- (void)cancel { [self _finish:NV_INTERACTION_EVENT_POINTER_CANCEL]; }

/// Stops sampling first: activation may close the menu.
- (void)_finish:(NvInteractionEvent)kind {
  if (_timer == nil) return;
  [_timer invalidate];
  _timer = nil;
  [self _send:kind];
  _scrubEngaged = NO;
}

- (void)_send:(NvInteractionEvent)kind {
  const NSPoint cursor = NSEvent.mouseLocation;
  const bool hits = kind == NV_INTERACTION_EVENT_POINTER_MOVE || kind == NV_INTERACTION_EVENT_POINTER_UP;
  if (hits && !_scrubEngaged) {
    const double dx = cursor.x - _scrubOrigin.x, dy = cursor.y - _scrubOrigin.y;
    if (dx * dx + dy * dy >= static_cast<double>(nv::apple::kScrubSlopPx * nv::apple::kScrubSlopPx)) _scrubEngaged = YES;
  }
  BOOL nativeCommitted = NO;
  if (_driveControlAtScreenPoint != nil) {
    if (kind == NV_INTERACTION_EVENT_POINTER_CANCEL) (void)_driveControlAtScreenPoint(cursor, kind);
    else if (hits && _scrubEngaged) nativeCommitted = _driveControlAtScreenPoint(cursor, kind);
  }
  (void)[_host dispatchScrub:kind
                      nodeId:(hits && !nativeCommitted) ? _nodeAtScreenPoint(cursor) : 0u
                       point:cursor
                   pointerId:1u
                 pointerType:NV_POINTER_TYPE_MOUSE
                   timestamp:0.0];
}

@end

@implementation NvMacContextMenuContainerView

- (nullable NSMenu *)menuForEvent:(NSEvent *)event {
  if (self.nvContextMenuTarget != nil) {
    self.nvContextMenuTarget.anchorView = self;
    if (event != nil && self.window != nil) {
      self.nvContextMenuTarget.lastClickScreenPoint = [self.window convertPointToScreen:event.locationInWindow];
      self.nvContextMenuTarget.hasLastClickScreenPoint = YES;
    } else {
      self.nvContextMenuTarget.lastClickScreenPoint = [NSEvent mouseLocation];
      self.nvContextMenuTarget.hasLastClickScreenPoint = YES;
    }
    NSMenu *m = [self.nvContextMenuTarget buildContextMenu];
    if (m != nil) return m;
  }
  return [super menuForEvent:event];
}

@end

#endif

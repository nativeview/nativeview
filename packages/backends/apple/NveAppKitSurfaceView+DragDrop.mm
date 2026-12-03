#import "NveAppKitSurfaceViewInternal.h"
#import "NveAppleComponentHost.h"
#import "NveMacLabelField.h"

#include <nve/host/drag_events.hpp>

using nve::apple::MacDropTargetInfo;

namespace {

struct MacDropHitResult {
  uint32_t target{0u};
  uint8_t effect{NVE_DROP_EFFECT_NONE};
  bool blocked{false};
};

NSDragOperation mac_drag_operation(uint8_t drop_effect) noexcept {
  switch (drop_effect) {
    case NVE_DROP_EFFECT_COPY: return NSDragOperationCopy;
    case NVE_DROP_EFFECT_MOVE: return NSDragOperationMove;
    case NVE_DROP_EFFECT_LINK: return NSDragOperationLink;
    default: return NSDragOperationNone;
  }
}

NSArray<NSString *> *file_paths_from_pasteboard(NSPasteboard *pb) {
  if (pb == nil) return nil;
  NSArray *urls = [pb readObjectsForClasses:@[ [NSURL class] ]
                                    options:@{NSPasteboardURLReadingFileURLsOnlyKey : @YES}];
  if (urls.count == 0u) return nil;
  NSMutableArray<NSString *> *out = [NSMutableArray arrayWithCapacity:urls.count];
  for (id item in urls) {
    if ([item isKindOfClass:[NSURL class]] && ((NSURL *)item).isFileURL) {
      NSString *p = ((NSURL *)item).path;
      if (p.length > 0u) [out addObject:p];
    }
  }
  return out.count > 0u ? out : nil;
}

}  // namespace

@implementation NveAppKitSurfaceView (DragDropInternal)

- (void)_clearCachedDragPayload {
  _hasCachedDragPayload = NO;
  _cachedDragSeq = 0;
  _cachedDragFiles = nil;
  _cachedDragText = nil;
}

- (void)_syncRegisteredDraggedTypes {
  if (!_dropTargets.empty() && !_dragTypesRegistered) {
    [self registerForDraggedTypes:@[ NSPasteboardTypeFileURL, NSPasteboardTypeString ]];
    _dragTypesRegistered = YES;
  } else if (_dropTargets.empty() && _dragTypesRegistered) {
    [self unregisterDraggedTypes];
    _dragTypesRegistered = NO;
    _activeDropNode = 0u;
    _activeDragSession = 0u;
    [self _clearCachedDragPayload];
  }
}

@end

@implementation NveAppKitSurfaceView (DragDrop)

- (BOOL)_isNodeOrAncestorDisabled:(uint32_t)nodeId {
  if (nodeId == 0u) return NO;
  if (_disabledNodes.contains(nodeId)) return YES;
  NSView *cur = [self.nveHost nativeViewForNodeId:nodeId];
  while (cur != nil && cur != self) {
    const uint32_t nid = [self.nveHost nodeIdForNativeView:cur];
    if (nid != 0u && _disabledNodes.contains(nid)) return YES;
    cur = cur.superview;
  }
  return NO;
}

- (MacDropHitResult)_dropTargetInView:(NSView *)container
                           localPoint:(NSPoint)pt
                             hasFiles:(BOOL)hasFiles
                              hasText:(BOOL)hasText {
  if (container == self.nveHost.contentContainerView && [self.nveHost hasOpenModalOverlay]) {
    return MacDropHitResult{0u, NVE_DROP_EFFECT_NONE, true};
  }
  const uint32_t containerId = container != self ? [self.nveHost nodeIdForNativeView:container] : 0u;
  // Reached through an overflow-visible ancestor, `pt` may lie outside `container`'s own box:
  // then only its overflowing children can take (or block) the drop, as `-hitTest:` decides.
  const bool inside = container == self || NSPointInRect(pt, container.bounds);
  const bool containerOpaqueBlocker = inside && containerId != 0u && _opaqueBlockers.contains(containerId) &&
                                      ![container isKindOfClass:[NveLabelTextField class]];
  if (containerId != 0u && _disabledNodes.contains(containerId)) {
    return MacDropHitResult{0u, NVE_DROP_EFFECT_NONE, containerOpaqueBlocker};
  }

  bool blocked = false;
  NSView *childHolder = [self nveChildContainerForParentView:container];
  NSPoint childPt = pt;
  if (childHolder != container && [container isKindOfClass:[NSScrollView class]]) {
    NSScrollView *sv = (NSScrollView *)container;
    childPt = NSMakePoint(pt.x + sv.contentView.bounds.origin.x, pt.y + sv.contentView.bounds.origin.y);
  }
  NSArray<NSView *> *subs = childHolder.subviews;
  for (NSInteger i = static_cast<NSInteger>(subs.count) - 1; i >= 0; --i) {
    NSView *sub = subs[static_cast<NSUInteger>(i)];
    if (sub.hidden || sub.alphaValue <= 0.001 ||
        (!NSPointInRect(childPt, sub.frame) && nve::apple::clips_overflow(sub))) {
      continue;
    }
    const NSPoint subPt = NSMakePoint(childPt.x - sub.frame.origin.x, childPt.y - sub.frame.origin.y);
    const MacDropHitResult subHit = [self _dropTargetInView:sub
                                                 localPoint:subPt
                                                   hasFiles:hasFiles
                                                    hasText:hasText];
    if (subHit.target != 0u) return subHit;
    // Propagate opaque-blocker hits upward through transparent wrappers to stop lower siblings
    // underneath, while still letting an enclosing DropZone accept drops over its own children.
    if (subHit.blocked) {
      blocked = true;
      break;
    }
  }
  if (inside && containerId != 0u) {
    if (const auto it = _dropTargets.find(containerId); it != _dropTargets.end()) {
      const MacDropTargetInfo &info = it->second;
      if (nve::host::drag_accepts_external_drop(info.accept, info.events, hasFiles == YES, hasText == YES,
                                                hasFiles == YES)) {
        return MacDropHitResult{containerId, nve::host::effective_drop_effect(info.drop_effect), true};
      }
    }
  }
  return MacDropHitResult{0u, NVE_DROP_EFFECT_NONE, blocked || containerOpaqueBlocker};
}

- (NSDragOperation)handleExternalDragUpdatedAtPoint:(NSPoint)point
                                          filePaths:(nullable NSArray<NSString *> *)filePaths
                                               text:(nullable NSString *)text {
  const BOOL hasFiles = filePaths.count > 0u;
  const BOOL hasText = text.length > 0u;
  const MacDropHitResult hit = [self _dropTargetInView:self
                                            localPoint:point
                                              hasFiles:hasFiles
                                               hasText:hasText];
  const uint32_t target = hit.target;
  uint8_t effect = hit.effect;
  const float x = static_cast<float>(point.x);
  const float y = static_cast<float>(point.y);
  if (target != _activeDropNode) {
    if (_activeDropNode != 0u) {
      const uint32_t prev = _activeDropNode;
      const uint32_t prevSess = _activeDragSession;
      _activeDropNode = 0u;
      (void)[self.nveHost dispatchExternalDragEvent:NVE_DRAG_DROP_EVENT_DRAG_LEAVE
                                             nodeId:prev
                                                  x:x
                                                  y:y
                                          sessionId:prevSess
                                         dropEffect:NVE_DROP_EFFECT_NONE
                                          filePaths:nil
                                               text:nil];
    }
    // Re-verify `target` after synchronous `DRAG_LEAVE` dispatch in case the handler unmounted
    // or disabled it.
    if (target != 0u) {
      const auto it = _dropTargets.find(target);
      if (it == _dropTargets.end() || [self _isNodeOrAncestorDisabled:target] ||
          !nve::host::drag_accepts_external_drop(it->second.accept, it->second.events, hasFiles == YES, hasText == YES,
                                                 hasFiles == YES)) {
        _activeDragSession = 0u;
        return NSDragOperationNone;
      }
      effect = nve::host::effective_drop_effect(it->second.drop_effect);
      if (_activeDragSession == 0u) _activeDragSession = ++_dragSessionSeq;
      _activeDropNode = target;
      (void)[self.nveHost dispatchExternalDragEvent:NVE_DRAG_DROP_EVENT_DRAG_ENTER
                                             nodeId:target
                                                  x:x
                                                  y:y
                                          sessionId:_activeDragSession
                                         dropEffect:effect
                                          filePaths:filePaths
                                               text:text];
    } else {
      _activeDragSession = 0u;
    }
  } else if (target != 0u) {
    (void)[self.nveHost dispatchExternalDragEvent:NVE_DRAG_DROP_EVENT_DRAG_OVER
                                           nodeId:target
                                                x:x
                                                y:y
                                        sessionId:_activeDragSession
                                       dropEffect:effect
                                        filePaths:nil
                                             text:nil];
  }
  return target != 0u ? mac_drag_operation(effect) : NSDragOperationNone;
}

- (void)handleExternalDragExited {
  [self _clearCachedDragPayload];
  if (_activeDropNode == 0u) return;
  const uint32_t prev = _activeDropNode;
  const uint32_t prevSess = _activeDragSession;
  _activeDropNode = 0u;
  _activeDragSession = 0u;
  (void)[self.nveHost dispatchExternalDragEvent:NVE_DRAG_DROP_EVENT_DRAG_LEAVE
                                         nodeId:prev
                                              x:-1.0f
                                              y:-1.0f
                                      sessionId:prevSess
                                     dropEffect:NVE_DROP_EFFECT_NONE
                                      filePaths:nil
                                           text:nil];
}

- (BOOL)handleExternalDropAtPoint:(NSPoint)point
                        filePaths:(nullable NSArray<NSString *> *)filePaths
                             text:(nullable NSString *)text {
  [self _clearCachedDragPayload];
  const BOOL hasFiles = filePaths.count > 0u;
  const BOOL hasText = text.length > 0u;
  const MacDropHitResult hit = [self _dropTargetInView:self
                                            localPoint:point
                                              hasFiles:hasFiles
                                               hasText:hasText];
  uint32_t target = hit.target;
  uint8_t effect = hit.effect;
  const uint32_t prev = _activeDropNode;
  const uint32_t sess = _activeDragSession != 0u ? _activeDragSession : ++_dragSessionSeq;
  _activeDropNode = 0u;
  _activeDragSession = 0u;
  const float x = static_cast<float>(point.x);
  const float y = static_cast<float>(point.y);
  if (prev != 0u && target != prev) {
    (void)[self.nveHost dispatchExternalDragEvent:NVE_DRAG_DROP_EVENT_DRAG_LEAVE
                                           nodeId:prev
                                                x:x
                                                y:y
                                        sessionId:sess
                                       dropEffect:NVE_DROP_EFFECT_NONE
                                        filePaths:nil
                                             text:nil];
    if (target != 0u) {
      const auto it = _dropTargets.find(target);
      if (it == _dropTargets.end() || [self _isNodeOrAncestorDisabled:target] ||
          !nve::host::drag_accepts_external_drop(it->second.accept, it->second.events, hasFiles == YES, hasText == YES,
                                                 hasFiles == YES)) {
        target = 0u;
      } else {
        effect = nve::host::effective_drop_effect(it->second.drop_effect);
      }
    }
  }
  if (target == 0u) return NO;
  return [self.nveHost dispatchExternalDragEvent:NVE_DRAG_DROP_EVENT_DROP
                                          nodeId:target
                                               x:x
                                               y:y
                                       sessionId:sess
                                      dropEffect:effect
                                       filePaths:filePaths
                                            text:text];
}

- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)sender {
  NSPasteboard *pb = sender.draggingPasteboard;
  _cachedDragSeq = sender.draggingSequenceNumber;
  _cachedDragFiles = file_paths_from_pasteboard(pb);
  _cachedDragText = [pb stringForType:NSPasteboardTypeString];
  _hasCachedDragPayload = YES;
  const NSPoint localPt = [self convertPoint:sender.draggingLocation fromView:nil];
  return [self handleExternalDragUpdatedAtPoint:localPt filePaths:_cachedDragFiles text:_cachedDragText];
}

- (NSDragOperation)draggingUpdated:(id<NSDraggingInfo>)sender {
  if (!_hasCachedDragPayload || _cachedDragSeq != sender.draggingSequenceNumber) {
    NSPasteboard *pb = sender.draggingPasteboard;
    _cachedDragSeq = sender.draggingSequenceNumber;
    _cachedDragFiles = file_paths_from_pasteboard(pb);
    _cachedDragText = [pb stringForType:NSPasteboardTypeString];
    _hasCachedDragPayload = YES;
  }
  const NSPoint localPt = [self convertPoint:sender.draggingLocation fromView:nil];
  return [self handleExternalDragUpdatedAtPoint:localPt filePaths:_cachedDragFiles text:_cachedDragText];
}

- (void)draggingExited:(id<NSDraggingInfo>)sender {
  (void)sender;
  [self handleExternalDragExited];
}

- (BOOL)performDragOperation:(id<NSDraggingInfo>)sender {
  NSPasteboard *pb = sender.draggingPasteboard;
  NSArray<NSString *> *files = (_hasCachedDragPayload && _cachedDragSeq == sender.draggingSequenceNumber)
                                   ? _cachedDragFiles
                                   : file_paths_from_pasteboard(pb);
  NSString *text = (_hasCachedDragPayload && _cachedDragSeq == sender.draggingSequenceNumber)
                       ? _cachedDragText
                       : [pb stringForType:NSPasteboardTypeString];
  const NSPoint localPt = [self convertPoint:sender.draggingLocation fromView:nil];
  return [self handleExternalDropAtPoint:localPt filePaths:files text:text];
}

@end

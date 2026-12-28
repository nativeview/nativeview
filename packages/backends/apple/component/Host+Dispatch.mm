#import "HostInternal.h"

#include <nv/host/drag_events.hpp>
#include <nv/host/scroll_snap.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstring>
#include <limits>
#include <memory>
#include <string>
#include <utility>
#include <vector>

namespace {
struct ScopedActiveScene {
  __unsafe_unretained NvAppleComponentHost *host;
  const nv::host::RuntimeSceneGuard *_Nullable prev;
  ScopedActiveScene(NvAppleComponentHost *h, const nv::host::RuntimeSceneGuard *_Nullable next) noexcept
      : host(h), prev(h->_activeScene) {
    h->_activeScene = next;
  }
  ~ScopedActiveScene() noexcept { host->_activeScene = prev; }
};
}  // namespace

@implementation NvAppleComponentHost (Dispatch)

- (BOOL)applyPropsDictionary:(NSDictionary<NSString *, id> *)props {
  if (_reconciling) {
    NSDictionary<NSString *, id> *copy = [props copy];  // the caller may mutate it before next turn
    [self _deferToNextTurn:^(NvAppleComponentHost *host) { [host applyPropsDictionary:copy]; }];
    return YES;
  }
  _arena.reset();
  const std::vector<NvMapEntry> entries = nv::apple::map_entries_from_dictionary(props, _arena);
  bool changed = false;
  const NvRuntimeStatus st =
      _session.set_props(entries.empty() ? nullptr : entries.data(), static_cast<uint32_t>(entries.size()), &changed);
  _arena.reset();
  if (st != NV_RUNTIME_OK) return NO;
  [self renderFrame];
  return YES;
}

- (BOOL)applyHotPatch:(NSData *)patch {
  if (_reconciling) {
    NSData *copy = [patch copy];
    [self _deferToNextTurn:^(NvAppleComponentHost *host) { [host applyHotPatch:copy]; }];
    return YES;
  }
  bool changed = false;
  const auto st = _session.apply_hot_patch(
      std::span<const uint8_t>(static_cast<const uint8_t *>(patch.bytes), patch.length), &changed);
  [self renderFrame];
  return st == NV_RUNTIME_OK && changed;
}

- (uint32_t)_dispatchBatch:(NvEventBatch)batch {
  uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
  (void)_session.dispatch_events_ex(batch, nullptr, &disp);
  [self renderFrame];
  return disp;
}

- (void)_dispatchEvent:(const NvEvent &)ev {
  alignas(NV_EVENT_ALIGN) const NvEvent aligned = ev;
  [self _dispatchBatch:NvEventBatch{&aligned, nullptr, 1u, 0u}];
}

- (void)dispatchOwnedEvents:(nv::host::OwnedEvents)events {
  if (events.empty()) return;
  if (_reconciling) {
    auto shared = std::make_shared<nv::host::OwnedEvents>(std::move(events));
    [self _deferToNextTurn:^(NvAppleComponentHost *host) {
      [host dispatchOwnedEvents:std::move(*shared)];
    }];
    return;
  }
  for (const NvEvent &ev : events.events()) {
    if (nv::host::is_interaction_event(ev, NV_INTERACTION_EVENT_FOCUS)) _trackedFocusedNodeId = ev.node;
    else if (nv::host::is_interaction_event(ev, NV_INTERACTION_EVENT_BLUR) && ev.node == _trackedFocusedNodeId) {
      _trackedFocusedNodeId = 0u;
    }
  }
  [self _dispatchBatch:events.batch()];
}

- (BOOL)withSceneReader:(void (^)(const nv::host::SceneReader &scene))fn {
  if (fn == nil) return NO;
  if (_activeScene != nullptr) {
    fn(_activeScene->reader());
    return YES;
  }
  auto guard = _session.acquire_scene();
  if (!guard) return NO;
  const ScopedActiveScene activeScope(self, &*guard);
  fn(guard->reader());
  return YES;
}

- (BOOL)isSubtreeDisabledForNodeId:(uint32_t)nodeId {
  auto guard = _activeScene == nullptr ? _session.acquire_scene() : std::nullopt;
  const nv::host::SceneReader *sr = _activeScene != nullptr ? &_activeScene->reader() : (guard ? &guard->reader() : nullptr);
  if (sr == nullptr) return NO;
  const uint32_t idx = nv::host::node_index(nodeId);
  const NvNodeRow *row = sr->row(idx);
  return row != nullptr && row->generation == nv::host::node_generation(nodeId) && nv::host::is_subtree_disabled(*sr, idx);
}

- (void)dispatchPressOnNodeId:(uint32_t)nodeId x:(float)x y:(float)y {
  if (_reconciling) {
    [self _deferToNextTurn:^(NvAppleComponentHost *host) { [host dispatchPressOnNodeId:nodeId x:x y:y]; }];
    return;
  }
  if ([self isSubtreeDisabledForNodeId:nodeId]) return;
  [self _dispatchEvent:nv::host::EventFactory{_surfaceId}.press(nodeId, x, y)];
}

- (uint32_t)dispatchScrub:(NvInteractionEvent)kind
                    nodeId:(uint32_t)nodeId
                     point:(CGPoint)point
                 pointerId:(uint32_t)pointerId
               pointerType:(uint8_t)pointerType
                 timestamp:(NSTimeInterval)timestamp {
  if (_reconciling) {
    [self _deferToNextTurn:^(NvAppleComponentHost *host) {
      (void)[host dispatchScrub:kind nodeId:nodeId point:point pointerId:pointerId pointerType:pointerType timestamp:timestamp];
    }];
    return 0u;
  }
  if (_tornDown || !_appAttached) return 0u;
  _rawPointerEvents.clear();
  const uint64_t ts = timestamp > 0.0 ? static_cast<uint64_t>(timestamp * 1e6) : nv::host::EventFactory::now_us();
  if (!_rawPointerEvents.push_pointer_scrub(_surfaceId, ts, kind, static_cast<float>(point.x),
                                            static_cast<float>(point.y), pointerId, pointerType, nodeId)) {
    return 0u;
  }
  bool changed = false;
  uint32_t outcome = 0u;
  if (![self _dispatchRawEvents:&outcome changed:&changed] || _tornDown) return outcome;
  [self _finishRawDispatch:changed outcome:outcome];
  return outcome;
}

- (BOOL)consumeRawPointerRelease { return [self _consumeRawPointerRelease]; }

- (void)dispatchFocusOnNodeId:(uint32_t)nodeId focused:(BOOL)focused {
  if (_reconciling) {
    [self _deferToNextTurn:^(NvAppleComponentHost *host) { [host dispatchFocusOnNodeId:nodeId focused:focused]; }];
    return;
  }
  if (focused) {
    if (_virtualFocusedNodeId != 0u && _virtualFocusedNodeId != nodeId) {
      const uint32_t prev = _virtualFocusedNodeId;
      _virtualFocusedNodeId = 0u;
      [self _dispatchEvent:nv::host::EventFactory{_surfaceId}.focus(prev, false)];
    }
    _trackedFocusedNodeId = nodeId;
  } else if (_trackedFocusedNodeId == nodeId) {
    _trackedFocusedNodeId = 0u;
  }
  [self _dispatchEvent:nv::host::EventFactory{_surfaceId}.focus(nodeId, focused == YES)];
}

- (void)dispatchCustomEvent:(NSString *)name
               payloadBytes:(nullable NSData *)payloadBytes
                   onNodeId:(uint32_t)nodeId
                      flags:(uint32_t)flags {
  if (name.length == 0u) return;
  if (_reconciling) {
    NSString *nameCopy = [name copy];
    NSData *payloadCopy = [payloadBytes copy];
    [self _deferToNextTurn:^(NvAppleComponentHost *host) {
      [host dispatchCustomEvent:nameCopy payloadBytes:payloadCopy onNodeId:nodeId flags:flags];
    }];
    return;
  }
  const char *utf8 = name.UTF8String;
  if (utf8 == nullptr || *utf8 == '\0') return;
  const std::span<const uint8_t> data =
      payloadBytes.length > 0u
          ? std::span<const uint8_t>(static_cast<const uint8_t *>(payloadBytes.bytes), payloadBytes.length)
          : std::span<const uint8_t>();
  nv::host::OwnedEvents evs;
  if (!evs.push_custom(_surfaceId, nodeId, nv::host::EventFactory::now_us(), std::string_view(utf8), data, flags)) {
    return;
  }
  [self _dispatchBatch:evs.batch()];
}

- (void)dispatchCustomEvent:(NSString *)name onNodeId:(uint32_t)nodeId flags:(uint32_t)flags {
  if (nodeId == 0u) return;
  [self dispatchCustomEvent:name payloadBytes:nil onNodeId:nodeId flags:flags];
}

- (void)dispatchCustomEvent:(NSString *)name onNodeId:(uint32_t)nodeId {
  [self dispatchCustomEvent:name onNodeId:nodeId flags:NV_EVENT_FLAG_NO_BUBBLE];
}

- (void)_enqueuePendingScroll:(nv::apple::PendingScrollEvent)ev {
  for (auto &slot : _pendingScrollEvents) {
    if (slot.kind == ev.kind && slot.node_id == ev.node_id) {
      slot.x = ev.x;
      slot.y = ev.y;
      slot.cw = ev.cw;
      slot.ch = ev.ch;
      slot.item_index_plus_one = ev.item_index_plus_one;
      return;
    }
  }
  _pendingScrollEvents.push_back(ev);
}

- (std::optional<NvEvent>)_prepareValidatedScrollEvent:(const nv::apple::PendingScrollEvent &)ev {
  if (ev.node_id == 0u) return std::nullopt;
  const nv::host::EventFactory f{_surfaceId};
  if (ev.kind == NV_SCROLL_EVENT_PREPARE) {
    if (![self _canDispatchScrollKind:ev.kind nodeId:ev.node_id]) return std::nullopt;
    if (!std::isfinite(ev.x) || !std::isfinite(ev.y) || !std::isfinite(ev.cw) || !std::isfinite(ev.ch) ||
        ev.cw < 0.0f || ev.ch < 0.0f) {
      return std::nullopt;
    }
    // Speculative lookahead rect: MUST NOT mutate runtime `scroll_offset`.
    return f.scroll_prepare(ev.node_id, ev.x, ev.y, ev.cw, ev.ch);
  }
  BOOL wantsScrollEvent = YES;
  if (ev.kind == NV_SCROLL_EVENT_SCROLL) {
    if (![self _scrollNodeLive:ev.node_id wantsScrollEvent:&wantsScrollEvent]) return std::nullopt;
  } else if (![self _canDispatchScrollKind:ev.kind nodeId:ev.node_id]) {
    return std::nullopt;
  }
  const float sx = std::isfinite(ev.x) ? ev.x : 0.0f;
  const float sy = std::isfinite(ev.y) ? ev.y : 0.0f;
  const float scw = (std::isfinite(ev.cw) && ev.cw >= 0.0f) ? ev.cw : 0.0f;
  const float sch = (std::isfinite(ev.ch) && ev.ch >= 0.0f) ? ev.ch : 0.0f;
  float rx = sx, ry = sy;
  (void)_session.scroll_to(ev.node_id, sx, sy, &rx, &ry);
  [_reconciler recordNativeScrollOffset:CGPointMake(rx, ry) forNodeId:ev.node_id];
  _reconciler.focusedNodeId = [self _focusedNodeId];
  // Pass visual `(sx, sy)` (including rubber-band overscroll) for sticky placement & culling.
  if (_activeScene != nullptr) {
    [_reconciler updateScrollViewportForNodeId:ev.node_id offset:CGPointMake(sx, sy) scene:_activeScene->reader()];
  } else if (auto guard = _session.acquire_scene()) {
    const ScopedActiveScene activeScope(self, &*guard);
    [_reconciler updateScrollViewportForNodeId:ev.node_id offset:CGPointMake(sx, sy) scene:guard->reader()];
  }
  if (ev.kind == NV_SCROLL_EVENT_SCROLL && !wantsScrollEvent) return std::nullopt;
  return ev.kind == NV_SCROLL_EVENT_SNAP ? f.scroll_snap(ev.node_id, rx, ry, scw, sch, ev.item_index_plus_one)
                                         : f.scroll(ev.node_id, sx, sy, scw, sch);
}

- (void)_dispatchDeferredScrollEvents:(std::vector<nv::apple::PendingScrollEvent>)queued {
  if (_tornDown || queued.empty()) return;
  if (_reconciling) {
    for (const auto &ev : queued) [self _enqueuePendingScroll:ev];
    return;
  }
  nv::host::OwnedEvents local;
  local.swap(_drainScrollBatch);
  local.clear();
  for (const auto &ev : queued) {
    if (const auto built = [self _prepareValidatedScrollEvent:ev]) (void)local.push_raw(*built);
  }
  if (!local.empty()) [self _dispatchBatch:local.batch()];
  local.clear();
  if (_drainScrollBatch.empty()) _drainScrollBatch.swap(local);
}

- (void)_drainPendingScrollEvents {
  if (_tornDown || _reconciling || _drainingPendingScrolls || _pendingScrollEvents.empty()) return;
  _drainingPendingScrolls = YES;
  constexpr uint32_t kMaxInlineDrainIterations = 2u;
  for (uint32_t iter = 0u; iter < kMaxInlineDrainIterations && !_tornDown && !_pendingScrollEvents.empty(); ++iter) {
    _drainScrollScratch.clear();
    _drainScrollScratch.swap(_pendingScrollEvents);
    _drainScrollBatch.clear();
    for (const auto &ev : _drainScrollScratch) {
      if (const auto built = [self _prepareValidatedScrollEvent:ev]) (void)_drainScrollBatch.push_raw(*built);
    }
    _drainScrollScratch.clear();
    if (_drainScrollBatch.empty()) continue;
    (void)_session.dispatch_events_ex(_drainScrollBatch.batch(), nullptr, nullptr);
    _drainScrollBatch.clear();
    [self _pumpInlineAfterScrollDrain];
  }
  if (!_tornDown && !_pendingScrollEvents.empty()) {
    auto overflow = std::make_shared<std::vector<nv::apple::PendingScrollEvent>>(std::move(_pendingScrollEvents));
    _pendingScrollEvents.clear();
    [self _deferToNextTurn:^(NvAppleComponentHost *host) {
      [host _dispatchDeferredScrollEvents:std::move(*overflow)];
    }];
  }
  _drainingPendingScrolls = NO;
}

- (void)_dispatchScrollKind:(NvScrollEvent)kind
                     nodeId:(uint32_t)nodeId
                          x:(float)x
                          y:(float)y
                         cw:(float)cw
                         ch:(float)ch
           itemIndexPlusOne:(uint32_t)itemIndexPlusOne {
  if (nodeId == 0u || _tornDown) return;
  if (kind == NV_SCROLL_EVENT_PREPARE &&
      (!std::isfinite(x) || !std::isfinite(y) || !std::isfinite(cw) || !std::isfinite(ch) ||
       cw < 0.0f || ch < 0.0f)) {
    return;
  }
  const nv::apple::PendingScrollEvent pending{kind, nodeId, x, y, cw, ch, itemIndexPlusOne};
  if (_reconciling) {
    [self _enqueuePendingScroll:pending];
    return;
  }
  if (const auto built = [self _prepareValidatedScrollEvent:pending]) {
    if (kind == NV_SCROLL_EVENT_SCROLL) {
      bool changed = false;
      uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
      alignas(NV_EVENT_ALIGN) const NvEvent aligned = *built;
      (void)_session.dispatch_events_ex(NvEventBatch{&aligned, nullptr, 1u, 0u}, &changed, &disp);
      if (!_tornDown) [self drainEmittedEvents];
      if (changed) [self _schedulePump];
    } else {
      [self _dispatchEvent:*built];
    }
  }
}

- (void)dispatchScrollOnNodeId:(uint32_t)nodeId x:(float)x y:(float)y contentWidth:(float)cw contentHeight:(float)ch {
  [self _dispatchScrollKind:NV_SCROLL_EVENT_SCROLL nodeId:nodeId x:x y:y cw:cw ch:ch itemIndexPlusOne:0u];
}

- (void)dispatchScrollSnapOnNodeId:(uint32_t)nodeId x:(float)x y:(float)y contentWidth:(float)cw contentHeight:(float)ch {
  [self _dispatchScrollKind:NV_SCROLL_EVENT_SNAP nodeId:nodeId x:x y:y cw:cw ch:ch itemIndexPlusOne:0u];
}

- (void)dispatchScrollSnapOnNodeId:(uint32_t)nodeId
                                 x:(float)x
                                 y:(float)y
                      contentWidth:(float)cw
                     contentHeight:(float)ch
                  itemIndexPlusOne:(uint32_t)itemIndexPlusOne {
  [self _dispatchScrollKind:NV_SCROLL_EVENT_SNAP nodeId:nodeId x:x y:y cw:cw ch:ch itemIndexPlusOne:itemIndexPlusOne];
}

- (void)dispatchScrollPrepareOnNodeId:(uint32_t)nodeId x:(float)x y:(float)y width:(float)width height:(float)height {
  [self _dispatchScrollKind:NV_SCROLL_EVENT_PREPARE nodeId:nodeId x:x y:y cw:width ch:height itemIndexPlusOne:0u];
}

- (nv::host::SceneScrollSnapResult)resolveScrollSnapForNodeId:(uint32_t)nodeId
                                                     currentX:(float)currentX
                                                     currentY:(float)currentY
                                                   projectedX:(float)projectedX
                                                   projectedY:(float)projectedY
                                                    velocityX:(float)velocityX
                                                    velocityY:(float)velocityY
                                                viewportWidth:(float)viewportW
                                               viewportHeight:(float)viewportH
                                                 contentWidth:(float)contentW
                                                contentHeight:(float)contentH
                                               forceMandatory:(BOOL)forceMandatory {
  __block nv::host::SceneScrollSnapResult result{projectedX, projectedY, false, false, 0u};
  if (nodeId == 0u || _tornDown) return result;
  [self withSceneReader:^(const nv::host::SceneReader &scene) {
    const uint32_t idx = nv::host::node_index(nodeId);
    if (!scene.is_live(idx)) return;
    nv::host::SceneTables tables;
    tables.bind(scene);
    result = nv::host::resolve_scene_scroll_snap(
        scene, tables, idx, currentX, currentY, projectedX, projectedY, velocityX, velocityY,
        viewportW, viewportH, contentW, contentH, forceMandatory == YES);
  }];
  return result;
}

- (BOOL)scrollNodeHasAlwaysStop:(uint32_t)nodeId {
  if (nodeId == 0u || _tornDown) return NO;
  __block BOOL hasAlways = NO;
  [self withSceneReader:^(const nv::host::SceneReader &scene) {
    const uint32_t idx = nv::host::node_index(nodeId);
    if (!scene.is_live(idx)) return;
    nv::host::SceneTables tables;
    tables.bind(scene);
    hasAlways = nv::host::scene_scroll_has_always_stop(scene, tables, idx) ? YES : NO;
  }];
  return hasAlways;
}

- (void)dispatchTableEvent:(uint32_t)eventId
                  forTable:(uint64_t)tableKey
                    nodeId:(uint32_t)nodeId
                     flags:(uint32_t)flags
                   payload:(nullable const uint32_t *)payloadWords
              payloadCount:(NSUInteger)payloadCount
                     bytes:(nullable NSData *)bytes {
  if (nodeId == 0u) return;
  std::array<uint32_t, 6> words{};
  const size_t nwords =
      payloadWords != nullptr ? std::min<size_t>(static_cast<size_t>(payloadCount), words.size()) : 0u;
  if (nwords > 0u) {
    std::memcpy(words.data(), payloadWords, nwords * sizeof(uint32_t));
  }
  if (_reconciling) {
    NSData *bytesCopy = [bytes copy];
    [self _deferToNextTurn:^(NvAppleComponentHost *host) {
      [host dispatchTableEvent:eventId forTable:tableKey nodeId:nodeId flags:flags payload:nwords > 0u ? words.data() : nullptr payloadCount:nwords bytes:bytesCopy];
    }];
    return;
  }
  if ([self isSubtreeDisabledForNodeId:nodeId]) return;
  if (bytes != nil && bytes.length > std::numeric_limits<uint32_t>::max()) return;
  const uint32_t byteLen = bytes != nil ? static_cast<uint32_t>(bytes.length) : 0u;
  alignas(NV_EVENT_ALIGN) NvEvent ev =
      nv::host::EventFactory{_surfaceId}.base(tableKey, nodeId, eventId, flags);
  static_assert(sizeof(ev.payload) / sizeof(ev.payload[0]) == 6u,
                "NvEvent::payload must hold 6 u32 words");
  for (size_t i = 0u; i < nwords; ++i) ev.payload[i] = words[i];
  ev.bytes = RawEventBytes{0u, byteLen};
  const uint8_t *rawBytes = byteLen > 0u ? static_cast<const uint8_t *>(bytes.bytes) : nullptr;
  [self _dispatchBatch:NvEventBatch{&ev, rawBytes, 1u, byteLen}];
}

- (BOOL)dispatchExternalDragEvent:(NvDragDropEvent)kind
                           nodeId:(uint32_t)nodeId
                                x:(float)x
                                y:(float)y
                        sessionId:(uint32_t)sessionId
                       dropEffect:(uint8_t)dropEffect
                        filePaths:(nullable NSArray<NSString *> *)filePaths
                             text:(nullable NSString *)text {
  if (nodeId == 0u) return NO;
  if (_reconciling) {
    NSArray<NSString *> *pathsCopy = [filePaths copy];
    NSString *textCopy = [text copy];
    [self _deferToNextTurn:^(NvAppleComponentHost *host) {
      (void)[host dispatchExternalDragEvent:kind nodeId:nodeId x:x y:y sessionId:sessionId dropEffect:dropEffect filePaths:pathsCopy text:textCopy];
    }];
    return YES;
  }
  const float sx = std::isfinite(x) ? x : 0.0f;
  const float sy = std::isfinite(y) ? y : 0.0f;
  const uint64_t ts = nv::host::EventFactory::now_us();
  const bool hasFiles = filePaths != nil && filePaths.count > 0u;
  const bool hasText = text != nil && text.length > 0u;
  if (nv::host::drag_event_forbids_payload_bytes(kind) || (!hasFiles && !hasText)) {
    const uint32_t itemCount =
        hasFiles ? static_cast<uint32_t>(std::min<NSUInteger>(filePaths.count, NSUInteger{NV_DRAG_MAX_FILES}))
                 : (hasText ? 1u : 0u);
    alignas(NV_EVENT_ALIGN) const NvEvent ev =
        nv::host::make_external_drag_event(_surfaceId, nodeId, ts, kind, sx, sy, sessionId, dropEffect, itemCount);
    const NvRuntimeStatus st = _session.dispatch_events(NvEventBatch{&ev, nullptr, 1u, 0u});
    [self renderFrame];
    return st == NV_RUNTIME_OK ? YES : NO;
  }
  std::vector<std::string> paths;
  if (hasFiles) {
    paths.reserve(filePaths.count);
    for (NSString *p in filePaths) {
      if (const char *utf8 = p.UTF8String; utf8 != nullptr && *utf8 != '\0') paths.emplace_back(utf8);
    }
  }
  const std::string_view textSv = (hasText && text.UTF8String != nullptr) ? std::string_view(text.UTF8String)
                                                                          : std::string_view();
  nv::host::OwnedEvents evs;
  if (!nv::host::push_external_drag_event(evs, _surfaceId, nodeId, ts, kind, sx, sy, sessionId, dropEffect, paths,
                                           textSv)) {
    return NO;
  }
  const NvRuntimeStatus st = _session.dispatch_events(evs.batch());
  [self renderFrame];
  return st == NV_RUNTIME_OK ? YES : NO;
}

- (BOOL)pushHostEvent:(uint32_t)eventId
            serviceId:(uint32_t)serviceId
                bytes:(nullable const uint8_t *)bytes
               length:(size_t)length {
  const std::span<const uint8_t> payload =
      (bytes != nullptr && length > 0u) ? std::span<const uint8_t>(bytes, length)
                                        : std::span<const uint8_t>();
  return _session.push_host_event(serviceId, eventId, payload) == NV_RUNTIME_OK ? YES : NO;
}

@end

#import "ComponentHostInternal.h"

#include <nv/host/drag_events.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstring>
#include <limits>
#include <utility>

using nv::host::RuntimeSession;

NSErrorUserInfoKey const NvAppleRuntimeStatusErrorKey = @"NvRuntimeStatus";

static NSMapTable<NvPlatformView *, NvAppleComponentHost *> *nv_host_registry() {
  static NSMapTable *table = [NSMapTable weakToWeakObjectsMapTable];
  return table;
}

@implementation NvAppleHostWakeBox
- (void)onDisplayLink:(id)sender {
  (void)sender;
  [self.host renderFrame];
}
@end

@implementation NvAppleComponentHost {
  CFTimeInterval _lastTick;
  /// Last reported scene acquisition failure (`SceneError` + 1, 0 = none): logged once per change.
  uint32_t _reportedSceneFailure;
}

- (instancetype)initWithAdapter:(id<NvAppleComponentViewAdapter>)adapter errorDomain:(NSString *)errorDomain {
  auto session = RuntimeSession::create(nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION));
  if (!session) return nil;
  if ((self = [super init])) {
    _adapter = adapter;
    _errorDomain = [errorDomain copy];
    _session = std::move(*session);
    __weak NvAppleComponentHost *weakSelf = self;
    _reconciler = [[NvAppleSceneReconciler alloc] initWithAdapter:adapter
                                                         resources:^NSData *(uint32_t resourceId, uint64_t expectedKind) {
                                                           return [weakSelf resourceBytesForId:resourceId expectedKind:expectedKind];
                                                         }];
    _reconciler.componentHost = self;
    (void)_session.set_paragraph_measurer(&nv::apple::native_paragraph_measure,
                                          &nv::apple::native_paragraph_hit_test, nullptr);
    NvAppleHostWakeBox *box = [NvAppleHostWakeBox new];
    box.host = self;
    _wakeCtx = (void *)CFBridgingRetain(box);
    const NvRuntimeStatus wake = _session.set_wake_callback(
        [](void *ctx) {
          NvAppleHostWakeBox *b = (__bridge NvAppleHostWakeBox *)ctx;
          dispatch_async(dispatch_get_main_queue(), ^{
            [b.host _schedulePump];
          });
        },
        _wakeCtx);
    if (wake != NV_RUNTIME_OK) {  // never installed: nothing can fire it
      CFBridgingRelease(_wakeCtx);
      _wakeCtx = nullptr;
    }
    [nv_host_registry() setObject:self forKey:[adapter nvHostRootView]];
    [self _syncIntrinsicSizeCallback];
    [self _installMemoryPressureObservers];
    [self _installTopLayerInput];
  }
  return self;
}

- (void)teardownSession {
  _tornDown = YES;
  [self _cancelTickPacing];
  [self _removeMemoryPressureObservers];
  [self _removeTopLayerInput];
  if (_pairRequested) {
    [self disconnectPaired];
  }
  // Tear down all mounted views (including opt-in plugin observers/delegates) BEFORE resetting `_session`.
  [self clearNativeNodeViews];
  // Clearing both callbacks drains in-flight workers referencing `_wakeCtx`; only when BOTH clear
  // cleanly may the box die. If either fails (e.g. non-owner thread), leak rather than UAF.
  _onIntrinsicSizeInvalidated = nil;
  const NvRuntimeStatus clearIntrinsic = _session.clear_intrinsic_size_invalidated_callback();
  const NvRuntimeStatus clearWake = _session.clear_wake_callback();
  if (_wakeCtx != nullptr && clearIntrinsic == NV_RUNTIME_OK && clearWake == NV_RUNTIME_OK) {
    CFBridgingRelease(_wakeCtx);
    _wakeCtx = nullptr;
  }
  _appAttached = NO;
  // Destroy the runtime (and the app it owns) before unloading the app's code or unregistering host ops.
  _session.reset();
}

- (void)dealloc {
  [self teardownSession];
}

- (void)_deferToNextTurn:(void (^)(NvAppleComponentHost *host))block {
  if (_tornDown) return;
  __weak NvAppleComponentHost *weakSelf = self;
  dispatch_async(dispatch_get_main_queue(), ^{
    NvAppleComponentHost *host = weakSelf;
    if (host != nil && !host->_tornDown) block(host);
  });
}

+ (NvAppleComponentHost *)hostForRootView:(NvPlatformView *)rootView {
  return [nv_host_registry() objectForKey:rootView];
}

- (NSError *)_errorWithCode:(NSInteger)code description:(NSString *)description {
  return [NSError errorWithDomain:_errorDomain code:code userInfo:@{NSLocalizedDescriptionKey : description}];
}

- (NSError *)_runtimeError:(NSString *)what status:(NvRuntimeStatus)status {
  const std::string detail = _session.last_error();
  return [NSError errorWithDomain:_errorDomain
                             code:static_cast<NSInteger>(nv::host::module_error(status))
                         userInfo:@{
                           NSLocalizedDescriptionKey :
                               [NSString stringWithFormat:@"%@: %s", what, detail.empty() ? "runtime error" : detail.c_str()],
                           NvAppleRuntimeStatusErrorKey : @(static_cast<NSInteger>(status)),
                         }];
}

- (NSError *)_frame0Error:(NSString *)what status:(NvRuntimeStatus)status {
  const std::string detail = _session.last_error();
  const char *fallback = status == NV_RUNTIME_NOT_FOUND ? "Frame-0 not found or mismatched" : "runtime error";
  return [NSError errorWithDomain:_errorDomain
                             code:static_cast<NSInteger>(status)
                         userInfo:@{
                           NSLocalizedDescriptionKey :
                               [NSString stringWithFormat:@"%@: %s", what, detail.empty() ? fallback : detail.c_str()],
                           NvAppleRuntimeStatusErrorKey : @(static_cast<NSInteger>(status)),
                         }];
}

#pragma mark - Properties

- (uint32_t)surfaceId { return _surfaceId; }
- (BOOL)isAppAttached { return _appAttached; }
- (BOOL)isPaired { return _pairRequested; }
- (BOOL)isPairedConnected { return _session.pair_is_connected(); }
- (BOOL)dispatchesSynchronously { return (_appAttached && !_pairRequested) ? YES : NO; }
- (BOOL)isReconciling { return _reconciling; }
- (BOOL)hasReplayedFrame0 { return _hasReplayedFrame0; }
- (uint32_t)lastReconciledDirtyCount { return _reconciler.lastReconciledDirtyCount; }
- (uint32_t)lastReconciledRemovedCount { return _reconciler.lastReconciledRemovedCount; }
- (uint32_t)lastReconciledMovedCount { return _reconciler.lastReconciledMovedCount; }

- (uint32_t)nodeCount {
  NvRuntimeMetrics m{};
  return _session.metrics(&m) == NV_RUNTIME_OK ? m.live_nodes : 0u;
}

#pragma mark - App lifecycle

- (BOOL)_attachGetInterface:(NvGetInterfaceFn)getInterface
                  surfaceId:(uint32_t)surfaceId
                      error:(NSError **)error {
  // `attach_app_interface` swaps atomically inside `libnv_runtime`: on failure any running app
  // or pairing stays live and `_surfaceId` / `_pairRequested` stay untouched.
  const NvRuntimeStatus st = _session.attach_app_interface(getInterface);
  if (st != NV_RUNTIME_OK) {
    if (error) *error = [self _runtimeError:@"Failed to initialize NV surface instance" status:st];
    return NO;
  }
  _surfaceId = surfaceId;
  _appAttached = getInterface != nullptr;  // NULL detaches
  _pairRequested = NO;
  [self renderFrame];
  return YES;
}

- (BOOL)_loadAppModule:(NSString *)path carryState:(BOOL)carry error:(NSError **)error {
  if (path.length == 0) {
    if (error) *error = [self _errorWithCode:static_cast<NSInteger>(nv::host::ModuleError::Open) description:@"Empty dylib path"];
    return NO;
  }
  // The runtime stages a private copy (a rebuilt file always runs new code), swaps atomically (a
  // rejected module leaves the running app or pairing untouched), and unloads the old module only
  // after its app is destroyed: the host never `dlopen`s app code.
  const NvRuntimeStatus st = _session.load_app_module(path.UTF8String ?: "", carry);
  if (st != NV_RUNTIME_OK) {
    if (error) *error = [self _runtimeError:[NSString stringWithFormat:@"Loading %@ failed", path] status:st];
    return NO;
  }
  _appAttached = YES;
  _pairRequested = NO;
  [self renderFrame];
  return YES;
}

- (BOOL)attachInterface:(NvGetInterfaceFn)getInterface surfaceId:(uint32_t)surfaceId {
  return [self _attachGetInterface:getInterface surfaceId:surfaceId error:nil];
}

- (BOOL)loadDylibAtPath:(NSString *)dylibPath surfaceId:(uint32_t)surfaceId error:(NSError **)error {
  if (![self _loadAppModule:dylibPath carryState:NO error:error]) return NO;
  _surfaceId = surfaceId;
  return YES;
}

#pragma mark - Props, input, frames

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

- (void)_dispatchBatch:(NvEventBatch)batch {
  (void)_session.dispatch_events(batch);
  [self renderFrame];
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
  fn(guard->reader());
  return YES;
}

- (void)dispatchPressOnNodeId:(uint32_t)nodeId x:(float)x y:(float)y {
  if (_reconciling) {
    [self _deferToNextTurn:^(NvAppleComponentHost *host) { [host dispatchPressOnNodeId:nodeId x:x y:y]; }];
    return;
  }
  if (auto guard = _session.acquire_scene()) {
    const nv::host::SceneReader &scene = guard->reader();
    const uint32_t idx = nv::host::node_index(nodeId);
    const NvNodeRow *row = scene.row(idx);
    if (row != nullptr && row->generation == nv::host::node_generation(nodeId) &&
        nv::host::is_subtree_disabled(scene, idx)) {
      return;
    }
  }
  [self _dispatchEvent:nv::host::EventFactory{_surfaceId}.press(nodeId, x, y)];
}

- (void)dispatchFocusOnNodeId:(uint32_t)nodeId focused:(BOOL)focused {
  if (_reconciling) {
    [self _deferToNextTurn:^(NvAppleComponentHost *host) { [host dispatchFocusOnNodeId:nodeId focused:focused]; }];
    return;
  }
  if (focused) _trackedFocusedNodeId = nodeId;
  else if (_trackedFocusedNodeId == nodeId) _trackedFocusedNodeId = 0u;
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

- (void)dispatchScrollOnNodeId:(uint32_t)nodeId x:(float)x y:(float)y contentWidth:(float)cw contentHeight:(float)ch {
  if (nodeId == 0u) return;
  if (_reconciling) {
    [self _deferToNextTurn:^(NvAppleComponentHost *host) {
      [host dispatchScrollOnNodeId:nodeId x:x y:y contentWidth:cw contentHeight:ch];
    }];
    return;
  }
  const float sx = std::isfinite(x) ? x : 0.0f;
  const float sy = std::isfinite(y) ? y : 0.0f;
  const float scw = (std::isfinite(cw) && cw >= 0.0f) ? cw : 0.0f;
  const float sch = (std::isfinite(ch) && ch >= 0.0f) ? ch : 0.0f;
  float rx = sx, ry = sy;
  (void)_session.scroll_to(nodeId, sx, sy, &rx, &ry);
  [self _dispatchEvent:nv::host::EventFactory{_surfaceId}.scroll(nodeId, sx, sy, scw, sch)];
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

- (void)_schedulePump {
  if (_pumpScheduled || _tornDown) return;
  _pumpScheduled = YES;
  __weak NvAppleComponentHost *weakSelf = self;
  dispatch_async(dispatch_get_main_queue(), ^{
    NvAppleComponentHost *strongSelf = weakSelf;
    if (strongSelf == nil || strongSelf->_tornDown) return;
    strongSelf->_pumpScheduled = NO;
    [strongSelf renderFrame];
  });
}

- (void)_cancelDisplayLink {
  if (_displayLink == nil) return;
#if !TARGET_OS_OSX
  [(CADisplayLink *)_displayLink invalidate];
#else
  if (@available(macOS 14.0, *)) {
    [(CADisplayLink *)_displayLink invalidate];
  }
#endif
  _displayLink = nil;
}

- (void)_cancelTickTimer {
  if (_tickTimer == nil) return;
  dispatch_source_cancel(_tickTimer);
  _tickTimer = nil;
}

- (void)_cancelTickPacing {
  [self _cancelDisplayLink];
  [self _cancelTickTimer];
}

- (void)_armTickTimerMs:(uint32_t)delayMs {
  [self _cancelTickTimer];
  dispatch_source_t timer = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, dispatch_get_main_queue());
  const int64_t ns = static_cast<int64_t>(std::max<uint32_t>(1u, delayMs)) * NSEC_PER_MSEC;
  dispatch_source_set_timer(timer, dispatch_time(DISPATCH_TIME_NOW, ns), DISPATCH_TIME_FOREVER, NSEC_PER_MSEC);
  __weak NvAppleComponentHost *weakSelf = self;
  dispatch_source_set_event_handler(timer, ^{
    NvAppleComponentHost *strongSelf = weakSelf;
    if (strongSelf == nil || strongSelf->_tornDown || strongSelf->_tickTimer != timer) return;
    dispatch_source_cancel(timer);
    strongSelf->_tickTimer = nil;
    [strongSelf renderFrame];
  });
  _tickTimer = timer;
  dispatch_resume(timer);
}

- (void)_syncTickPacing:(NvTickOutcome)outcome {
  if (_tornDown) {
    [self _cancelTickPacing];
    return;
  }
  if (outcome.demand == NV_TICK_DEMAND_NEXT_FRAME) {
    [self _cancelTickTimer];
    if (_displayLink != nil) return;
    NvAppleHostWakeBox *target = [NvAppleHostWakeBox new];
    target.host = self;
#if !TARGET_OS_OSX
    CADisplayLink *link = [CADisplayLink displayLinkWithTarget:target selector:@selector(onDisplayLink:)];
    [link addToRunLoop:[NSRunLoop mainRunLoop] forMode:NSRunLoopCommonModes];
    _displayLink = link;
#else
    NSView *root = [_adapter nvHostRootView];
    if (@available(macOS 14.0, *)) {
      if (root.window != nil) {
        CADisplayLink *link = [root displayLinkWithTarget:target selector:@selector(onDisplayLink:)];
        [link addToRunLoop:[NSRunLoop mainRunLoop] forMode:NSRunLoopCommonModes];
        _displayLink = link;
        return;
      }
    }
    NSInteger fps = 60;
    if (@available(macOS 12.0, *)) {
      NSScreen *screen = root.window.screen ?: NSScreen.mainScreen;
      if (screen != nil && screen.maximumFramesPerSecond > 0) fps = screen.maximumFramesPerSecond;
    }
    [self _armTickTimerMs:static_cast<uint32_t>(std::max<NSInteger>(1, 1000 / std::max<NSInteger>(1, fps)))];
#endif
  } else if (outcome.demand == NV_TICK_DEMAND_AFTER_MS) {
    [self _cancelDisplayLink];
    [self _armTickTimerMs:std::max<uint32_t>(1u, outcome.next_tick_ms)];
  } else {
    [self _cancelTickPacing];
  }
}

- (void)renderFrame {
  if (_tornDown) return;
  if (_reconciling) {  // view updates re-entered us: tick after this reconcile finishes
    [self _schedulePump];
    return;
  }
  const CFTimeInterval now = CACurrentMediaTime();
  const float dt = _lastTick == 0.0 ? 0.0f : nv::host::clamp_dt_s(static_cast<float>(now - _lastTick));
  const uint64_t nowMs = static_cast<uint64_t>(std::max(0.0, now) * 1000.0);
  NvTickOutcome outcome{};
  if (_session.tick_ex(dt, nowMs, &outcome) == NV_RUNTIME_OK) {
    _lastTick = outcome.demand == NV_TICK_DEMAND_NEXT_FRAME ? now : 0.0;
    if (outcome.changed != 0u) [self syncNativeViewsFromHost];
    [self _syncTickPacing:outcome];
    [self drainEmittedEvents];
  } else {
    _lastTick = 0.0;
    [self _cancelTickPacing];
    [self drainEmittedEvents];
  }
}

- (void)drainEmittedEvents {
  id<NvAppleComponentViewAdapter> adapter = _adapter;
  NvEventBatch batch{};
  if (adapter == nil || _session.drain_emitted_events(&batch) != NV_RUNTIME_OK) return;
  if (batch.event_count == 0u || batch.events == nullptr) return;
  const BOOL wantsDict = [adapter respondsToSelector:@selector(nvWantsEventPayloadDictionary)]
                             ? [adapter nvWantsEventPayloadDictionary]
                             : YES;
  const BOOL respondsBytes = [adapter respondsToSelector:@selector(nvEmitEvent:payloadBytes:)];
  const BOOL wantsBytes = respondsBytes &&
                          ([adapter respondsToSelector:@selector(nvWantsEventPayloadBytes)]
                               ? [adapter nvWantsEventPayloadBytes]
                               : YES);
  if (!wantsDict && !wantsBytes) return;
  // Swap into a stack-owned batch (reusing `_emittedEvents` capacity in steady state) so re-entrant
  // runtime calls inside handlers never alias or invalidate the drained batch.
  nv::host::OwnedEvents local;
  local.swap(_emittedEvents);
  local.assign(batch);
  const NvEventBatch owned = local.batch();
  for (const NvEvent &ev : local.events()) {
    NSString *name = nv::apple::event_name(ev, owned);
    if (wantsBytes) [adapter nvEmitEvent:name payloadBytes:nv::apple::payload_bytes_from_event(ev, owned)];
    if (wantsDict) [adapter nvEmitEvent:name payload:nv::apple::payload_dictionary_from_event(ev, owned)];
  }
  local.clear();
  if (_emittedEvents.empty()) _emittedEvents.swap(local);
}

#pragma mark - Layout

- (void)updateSurfaceWidth:(float)width height:(float)height scaleFactor:(float)scaleFactor {
  if (!(width > 0.0f) || !(height > 0.0f)) return;
  // A resize from a layout pass inside reconcile would fail with BUSY and be lost: apply it next turn.
  if (_reconciling) {
    [self _deferToNextTurn:^(NvAppleComponentHost *host) {
      [host updateSurfaceWidth:width height:height scaleFactor:scaleFactor];
    }];
    return;
  }
  if (_session.set_viewport(width, height, scaleFactor > 0.0f ? scaleFactor : 1.0f) == NV_RUNTIME_OK) [self renderFrame];
}

- (BOOL)getRootLayoutSize:(CGSize *)outSize {
  auto guard = _session.acquire_scene();
  if (!guard || (*guard)->rect(1u) == nullptr) return NO;
  const NvLayoutRect *r = (*guard)->rect(1u);
  *outSize = CGSizeMake(r->width, r->height);
  return r->width > 0.0f || r->height > 0.0f;
}

#pragma mark - Views

- (NvPlatformView *)nativeViewForNodeId:(uint32_t)nodeId { return [_reconciler nativeViewForNodeId:nodeId]; }
- (uint32_t)nodeIdForNativeView:(NvPlatformView *)view { return [_reconciler nodeIdForNativeView:view]; }
- (void)clearNativeNodeViews {
  const BOOL prev = _reconciling; _reconciling = YES;
  [_reconciler clearNativeNodeViews];
  _reconciling = prev;
}
- (void)notifyMemoryPressure:(NvMemoryPressureLevel)level {
  (void)_session.notify_memory_pressure(level);
  [_reconciler notifyMemoryPressure:level];
}

- (void)forceResync {
  if (_reconciling) {
    [self _deferToNextTurn:^(NvAppleComponentHost *host) { [host forceResync]; }];
    return;
  }
  [_reconciler forceResync];
  if (_reconciler.mountedViewCount > 0u) {
    [self syncNativeViewsFromHost];
  }
}

- (void)registerTablePlugin:(std::shared_ptr<nv::apple::ComponentPlugin>)plugin {
  if (_reconciling) {
    [self _deferToNextTurn:^(NvAppleComponentHost *host) { [host registerTablePlugin:plugin]; }];
    return;
  }
  [_reconciler registerTablePlugin:std::move(plugin)];
  if (_reconciler.mountedViewCount > 0u) {
    [self syncNativeViewsFromHost];
  }
}

- (void)syncNativeViewsFromHost {
  if (_reconciling) return;
  NvRuntimeStatus status = NV_RUNTIME_OK;
  nv::host::SceneError sceneError = nv::host::SceneError::None;
  auto guard = _session.acquire_scene(&status, &sceneError);
  // A scene the reader rejects leaves the views on the last good frame: never silently.
  const uint32_t failure = guard ? 0u : static_cast<uint32_t>(sceneError) + 1u;
  if (failure != 0u && failure != _reportedSceneFailure) {
    NSLog(@"nv: published scene rejected (runtime status %d, SceneError %u): views keep the last frame",
          static_cast<int>(status), static_cast<unsigned>(sceneError));
  }
  _reportedSceneFailure = failure;
  if (!guard) return;
  // Hiding a closed overlay moves platform focus: record the focus before the sync.
  const uint32_t focusedBefore = [self _focusedNodeId];
  _reconciling = YES;
  _activeScene = &*guard;
  [_reconciler syncFromScene:guard->reader()];
  _activeScene = nullptr;
  _reconciling = NO;
  [self _settleOverlayFocusFrom:focusedBefore];
}

/// Payload of resource `id` matching `expectedKind` (copied: it borrows the scene guard).
- (NSData *)resourceBytesForId:(uint32_t)resourceId expectedKind:(uint64_t)expectedKind {
  auto lookup = [&](const nv::host::RuntimeSceneGuard &guard) -> NSData * {
    const auto res = guard.resource(resourceId);
    if (!res || res->kind.value != expectedKind || res->bytes.empty()) return nil;
    return [NSData dataWithBytes:res->bytes.data() length:res->bytes.size()];
  };
  if (_activeScene != nullptr) return lookup(*_activeScene);
  auto guard = _session.acquire_scene();
  return guard ? lookup(*guard) : nil;
}

@end

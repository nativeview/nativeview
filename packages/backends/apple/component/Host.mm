#import "HostInternal.h"
#import <nv/apple/text_layout.h>
#include <nv/host/environment.hpp>

#include <algorithm>
#include <cmath>
#include <utility>

using nv::host::RuntimeSession;

NSErrorUserInfoKey const NvAppleRuntimeStatusErrorKey = @"NvRuntimeStatus";

static NSMapTable<NvPlatformView *, NvAppleComponentHost *> *nv_host_registry() {
  static NSMapTable *table = [NSMapTable weakToWeakObjectsMapTable];
  return table;
}

static std::span<const uint8_t> nv_host_active_resource_span(void *ctx, uint32_t resource_id, uint64_t expected_kind) {
  NvAppleComponentHost *host = (__bridge NvAppleComponentHost *)ctx;
  if (host == nil || host->_activeScene == nullptr) return {};
  const auto res = host->_activeScene->resource(resource_id);
  if (!res || res->kind.value != expected_kind || res->bytes.empty()) return {};
  return res->bytes;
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
  /// The last frame's `color_scheme` scene fact (`NV_COLOR_SCHEME_*`).
  uint32_t _colorScheme;
}

- (instancetype)initWithAdapter:(id<NvAppleComponentViewAdapter>)adapter errorDomain:(NSString *)errorDomain {
  return [self initWithAdapter:adapter errorDomain:errorDomain surfaceId:1u];
}

- (instancetype)initWithAdapter:(id<NvAppleComponentViewAdapter>)adapter
                    errorDomain:(NSString *)errorDomain
                      surfaceId:(uint32_t)surfaceId {
  const uint32_t sid = surfaceId > 0u ? surfaceId : 1u;
  auto session = RuntimeSession::create(nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION),
                                        RuntimeSession::default_config(sid));
  if (!session) return nil;
  if ((self = [super init])) {
    _adapter = adapter;
    _errorDomain = [errorDomain copy];
    _session = std::move(*session);
    _surfaceId = sid;
    __weak NvAppleComponentHost *weakSelf = self;
    _reconciler = [[NvAppleSceneReconciler alloc] initWithAdapter:adapter
                                                         resources:^NSData *(uint32_t resourceId, uint64_t expectedKind) {
                                                           return [weakSelf resourceBytesForId:resourceId expectedKind:expectedKind];
                                                         }];
    _reconciler.componentHost = self;
    [_reconciler setResourceSpanProvider:nv::apple::ResourceSpanProvider{
        &nv_host_active_resource_span, (__bridge void *)self}];
    {
      nv::apple::NativePopoverCallbacks cb;
      cb.resolve_anchor = [weakSelf](uint32_t anchorNodeId) -> NvPlatformView * {
        NvAppleComponentHost *h = weakSelf;
        return h != nil ? [h->_reconciler nativeViewForNodeId:anchorNodeId] : nil;
      };
      cb.on_os_light_dismiss = [weakSelf](uint32_t overlayNodeId, uint32_t anchorNodeId) {
        (void)anchorNodeId;
        NvAppleComponentHost *h = weakSelf;
        if (h != nil) [h _handleNativePopoverOsLightDismissForNodeId:overlayNodeId];
      };
#if !TARGET_OS_OSX
      cb.make_press_recognizer = [weakSelf](float ox, float oy) -> UIGestureRecognizer * {
        NvAppleComponentHost *h = weakSelf;
        return h != nil ? [h _makeTopLayerPressRecognizerWithOffset:CGPointMake(ox, oy)] : nil;
      };
      cb.update_press_recognizer_offset = [weakSelf](UIGestureRecognizer *rec, float ox, float oy) {
        NvAppleComponentHost *h = weakSelf;
        if (h != nil) [h _updateTopLayerPressRecognizer:rec offset:CGPointMake(ox, oy)];
      };
#endif
      [_reconciler setNativePopoverCallbacks:std::move(cb)];
    }
    {
      nv::apple::ZoomTransitionCallbacks zcb;
      zcb.resolve_view = [weakSelf](uint32_t nodeId) -> NvPlatformView * {
        NvAppleComponentHost *h = weakSelf;
        return h != nil ? [h->_reconciler nativeViewForNodeId:nodeId] : nil;
      };
      zcb.on_os_dismiss = [weakSelf](uint32_t destNodeId) {
        NvAppleComponentHost *h = weakSelf;
        if (h != nil) [h _handleZoomTransitionOsDismissForNodeId:destNodeId];
      };
#if !TARGET_OS_OSX
      zcb.make_press_recognizer = [weakSelf](float ox, float oy) -> UIGestureRecognizer * {
        NvAppleComponentHost *h = weakSelf;
        return h != nil ? [h _makeTopLayerPressRecognizerWithOffset:CGPointMake(ox, oy)] : nil;
      };
      zcb.update_press_recognizer_offset = [weakSelf](UIGestureRecognizer *rec, float ox, float oy) {
        NvAppleComponentHost *h = weakSelf;
        if (h != nil) [h _updateTopLayerPressRecognizer:rec offset:CGPointMake(ox, oy)];
      };
#endif
      [_reconciler setZoomTransitionCallbacks:std::move(zcb)];
    }
    (void)_session.set_paragraph_measurer(&nv::apple::native_paragraph_measure,
                                          &nv::apple::native_paragraph_hit_test, nullptr);
    (void)_session.set_compositor_anim_caps(NV_COMP_ANIM_CAP_ALL);
    NvAppleHostWakeBox *box = [NvAppleHostWakeBox new];
    box.host = self;
    _wakeCtx = (void *)CFBridgingRetain(box);
    const NvRuntimeStatus wake = _session.set_wake_callback(
        [](void *ctx) {
          NvAppleHostWakeBox *b = (__bridge NvAppleHostWakeBox *)ctx;
          if (b->_pumpPosted.exchange(true, std::memory_order_acq_rel)) return;
          dispatch_async(dispatch_get_main_queue(), ^{
            b->_pumpPosted.store(false, std::memory_order_release);
            NvAppleComponentHost *strongSelf = b.host;
            if (strongSelf == nil || strongSelf->_tornDown) return;
            strongSelf->_pumpScheduled = NO;
            [strongSelf renderFrame];
          });
        },
        _wakeCtx);
    if (wake != NV_RUNTIME_OK) {  // never installed: nothing can fire it
      CFBridgingRelease(_wakeCtx);
      _wakeCtx = nullptr;
    }
    [nv_host_registry() setObject:self forKey:[adapter nvHostRootView]];
#if TARGET_OS_OSX
    {
      NvGestureSettings gs{};
      const double dbl_ms = [NSEvent doubleClickInterval] * 1000.0;
      if (dbl_ms > 0.0) gs.double_tap_ms = static_cast<NvDurationMs>(std::lround(dbl_ms));
      (void)_session.set_gesture_settings(&gs);
    }
#endif
    [self _pushHostEnvironment];
    [self _syncIntrinsicSizeCallback];
    [self _installMemoryPressureObservers];
    [self _installTopLayerInput];
    nv::apple::prewarm_text_stack_async();
  }
  return self;
}

- (void)teardownSession {
  _tornDown = YES;
  _pendingScrollEvents.clear();
  _drainScrollScratch.clear();
  _drainScrollBatch.clear();
  [self _cancelTickPacing];
  [self _removeMemoryPressureObservers];
  [self _removeTopLayerInput];
  if (_pairRequested) [self disconnectPaired];
  // Tear down all mounted views (including opt-in plugin observers/delegates) BEFORE resetting `_session`.
  [_reconciler setResourceSpanProvider:{}];
  [self _clearPluginLeafMeasurers];
  [self clearNativeNodeViews];
  // Clearing both callbacks drains in-flight workers referencing `_wakeCtx`; only when BOTH clear
  // cleanly may the box die. If either fails (e.g. non-owner thread), leak rather than UAF.
  _onBeforeFrame = nil;
  _onAfterFrame = nil;
  _onIntrinsicSizeInvalidated = nil;
  const NvRuntimeStatus clearIntrinsic = _session.clear_intrinsic_size_invalidated_callback();
  const NvRuntimeStatus clearWake = _session.clear_wake_callback();
  if (_wakeCtx != nullptr && clearIntrinsic == NV_RUNTIME_OK && clearWake == NV_RUNTIME_OK) {
    CFBridgingRelease(_wakeCtx);
    _wakeCtx = nullptr;
  }
  _appAttached = NO;
  _hasViewport = NO;
  ++_viewportGen;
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
- (nullable NvRuntimeHandle)runtimeHandle { return _session.handle(); }
- (void (^)(void))onBeforeFrame { return _onBeforeFrame; }
- (void)setOnBeforeFrame:(void (^)(void))onBeforeFrame { _onBeforeFrame = [onBeforeFrame copy]; }
- (void (^)(void))onAfterFrame { return _onAfterFrame; }
- (void)setOnAfterFrame:(void (^)(void))onAfterFrame { _onAfterFrame = [onAfterFrame copy]; }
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

- (void)adoptExternalSurfaceId:(uint32_t)surfaceId attached:(BOOL)attached {
  _surfaceId = surfaceId > 0u ? surfaceId : _surfaceId;
  _appAttached = attached;
  _pairRequested = NO;
  [self renderFrame];
}

#pragma mark - Frames

- (void)_schedulePump {
  if (_tornDown) return;
  if (_wakeCtx != nullptr) {
    NvAppleHostWakeBox *b = (__bridge NvAppleHostWakeBox *)_wakeCtx;
    if (b->_pumpPosted.exchange(true, std::memory_order_acq_rel)) return;
    _pumpScheduled = YES;
    dispatch_async(dispatch_get_main_queue(), ^{
      b->_pumpPosted.store(false, std::memory_order_release);
      NvAppleComponentHost *strongSelf = b.host;
      if (strongSelf == nil || strongSelf->_tornDown) return;
      strongSelf->_pumpScheduled = NO;
      [strongSelf renderFrame];
    });
    return;
  }
  if (_pumpScheduled) return;
  _pumpScheduled = YES;
  __weak NvAppleComponentHost *weakSelf = self;
  dispatch_async(dispatch_get_main_queue(), ^{
    NvAppleComponentHost *strongSelf = weakSelf;
    if (strongSelf == nil || strongSelf->_tornDown) return;
    strongSelf->_pumpScheduled = NO;
    [strongSelf renderFrame];
  });
}

- (void)renderFrame {
  if (_tornDown) return;
  if (_reconciling) {  // view updates re-entered us: tick after this reconcile finishes
    [self _schedulePump];
    return;
  }
  if (!_inFrameHook) {
    void (^beforeFrame)(void) = _onBeforeFrame;
    if (beforeFrame != nil) {
      _inFrameHook = YES;
      beforeFrame();
      _inFrameHook = NO;
      if (_tornDown) return;
    }
  }
  const CFTimeInterval now = CACurrentMediaTime();
  if (_renderFrameDepth == 0u) {
    _lastFrameStartNs = nv::host::steady_now_ns();
    _lastFrameEndNs = 0u;
  }
  const float dt = _lastTick == 0.0 ? 0.0f : nv::host::clamp_dt_s(static_cast<float>(now - _lastTick));
  const uint64_t nowMs = static_cast<uint64_t>(std::max(0.0, now) * 1000.0);
  ++_renderFrameDepth;
  _hasCurrentTickOutcome = NO;
  NvTickOutcome outcome{};
  if (_session.tick_ex(dt, nowMs, &outcome) == NV_RUNTIME_OK) {
    _lastTick = outcome.demand == NV_TICK_DEMAND_NEXT_FRAME ? now : 0.0;
    _currentTickOutcome = outcome;
    _hasCurrentTickOutcome = YES;
    if (outcome.changed != 0u) [self syncNativeViewsFromHost];
  } else {
    _lastTick = 0.0;
  }
  --_renderFrameDepth;
  if (_renderFrameDepth == 0u) {
    if (_hasCurrentTickOutcome) [self _syncTickPacing:_currentTickOutcome];
    else [self _cancelTickPacing];
    [self drainEmittedEvents];
  }
  if (_tornDown) return;
  if (!_inFrameHook) {
    void (^afterFrame)(void) = _onAfterFrame;
    if (afterFrame != nil) {
      _inFrameHook = YES;
      afterFrame();
      _inFrameHook = NO;
      if (_tornDown) return;
    }
  }
  if (_renderFrameDepth == 0u) {
    _lastFrameEndNs = nv::host::steady_now_ns();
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
  if (!(width > 0.0f) || !(height > 0.0f) || !std::isfinite(width) || !std::isfinite(height)) return;
  const float cleanScale = (scaleFactor > 0.0f && std::isfinite(scaleFactor)) ? scaleFactor : 1.0f;
  const uint64_t gen = ++_viewportGen;
  const BOOL unchanged = _hasViewport &&
                         std::fabs(width - _lastViewportWidth) <= 1e-3f &&
                         std::fabs(height - _lastViewportHeight) <= 1e-3f &&
                         std::fabs(cleanScale - _lastViewportScale) <= 1e-3f;
  // A resize from a layout pass inside reconcile would fail with BUSY and be lost: apply it next turn.
  if (_reconciling) {
    [self _deferToNextTurn:^(NvAppleComponentHost *host) {
      if (host->_viewportGen != gen) return;
      [host updateSurfaceWidth:width height:height scaleFactor:cleanScale];
    }];
    return;
  }
  if (unchanged) return;
  if (_session.set_viewport(width, height, cleanScale) == NV_RUNTIME_OK) {
    _hasViewport = YES;
    _lastViewportWidth = width;
    _lastViewportHeight = height;
    _lastViewportScale = cleanScale;
    [self renderFrame];
  }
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
  [self _disarmIdlePreallocObserver];
  const BOOL prev = _reconciling; _reconciling = YES;
  [_reconciler clearNativeNodeViews];
  _pendingScrollEvents.clear();
  _reconciling = prev;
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
  const BOOL measurerChanged = [self _registerPluginLeafMeasurer:plugin];
  [_reconciler registerTablePlugin:std::move(plugin)];
  [self _pushHostEnvironment];
  if (_reconciler.mountedViewCount > 0u) { if (measurerChanged) [self renderFrame]; else [self syncNativeViewsFromHost]; }
}

- (void)registerLazyTablePlugin:(nv::apple::LazyPluginDescriptor)descriptor {
  if (_reconciling) {
    [self _deferToNextTurn:^(NvAppleComponentHost *host) { [host registerLazyTablePlugin:descriptor]; }];
    return;
  }
  const BOOL measurerChanged = [self _registerLazyLeafMeasurer:descriptor.table_key fn:descriptor.leaf_measurer];
  [_reconciler registerLazyTablePlugin:descriptor];
  [self _pushHostEnvironment];
  if (_reconciler.mountedViewCount > 0u) { if (measurerChanged) [self renderFrame]; else [self syncNativeViewsFromHost]; }
}

/// Reports this host's toolkit, every registered plugin's table, and the native overlay presenter
/// (`NativePopoverManager`: `NSPopover` / `UIPopoverPresentationController`) to the runtime, which
/// replays it to every app it attaches: controls choose their OS-native leaf or popup only for
/// declared keys.
- (void)_pushHostEnvironment {
#if TARGET_OS_OSX
  constexpr uint32_t toolkit = NV_HOST_TOOLKIT_APPKIT;
#else
  constexpr uint32_t toolkit = NV_HOST_TOOLKIT_UIKIT;
#endif
  std::vector<uint64_t> keys = [_reconciler registeredTableKeys];
  keys.push_back(NV_HOST_CAP_NATIVE_OVERLAY);
#if !TARGET_OS_OSX && !TARGET_OS_TV
  if (@available(iOS 18.0, *)) {
    keys.push_back(NV_HOST_CAP_NATIVE_ZOOM_TRANSITION);
  }
#endif
  (void)nv::host::push_host_environment(_session, toolkit, keys);
}

- (NSUInteger)registeredPluginCount { return _reconciler.registeredPluginCount; }
- (NSUInteger)materializedPluginCount { return _reconciler.materializedPluginCount; }

- (void)_pumpInlineAfterScrollDrain {
  if (_tornDown || _reconciling) return;
  const CFTimeInterval now = CACurrentMediaTime();
  const uint64_t nowMs = static_cast<uint64_t>(std::max(0.0, now) * 1000.0);
  NvTickOutcome outcome{};
  if (_session.tick_ex(0.0f, nowMs, &outcome) == NV_RUNTIME_OK) {
    _lastTick = outcome.demand == NV_TICK_DEMAND_NEXT_FRAME ? now : 0.0;
    _currentTickOutcome = outcome;
    _hasCurrentTickOutcome = YES;
    if (outcome.changed != 0u) [self syncNativeViewsFromHost];
    if (_renderFrameDepth == 0u) {
      if (_hasCurrentTickOutcome) [self _syncTickPacing:_currentTickOutcome];
      else [self _cancelTickPacing];
      [self drainEmittedEvents];
    }
  } else {
    _lastTick = 0.0;
    _hasCurrentTickOutcome = NO;
    if (_renderFrameDepth == 0u) {
      [self _cancelTickPacing];
      [self drainEmittedEvents];
    }
  }
}

- (void)syncNativeViewsFromHost {
  if (_reconciling) return;
  const bool ownFrame = (_lastFrameStartNs == 0u || _lastFrameEndNs != 0u);
  if (ownFrame) { _lastFrameStartNs = nv::host::steady_now_ns(); _lastFrameEndNs = 0u; }
  uint32_t focusedBefore = 0u;
  {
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
    if (!guard) { if (ownFrame) _lastFrameEndNs = nv::host::steady_now_ns(); return; }
    // Apply color scheme before reconciling so native controls and popovers see the updated
    // `overrideUserInterfaceStyle` / `appearance` on the same frame.
    [self _applyColorScheme:guard->reader().facts().color_scheme()];
    // Hiding a closed overlay moves platform focus: record the focus before the sync.
    focusedBefore = [self _focusedNodeId];
    _reconciling = YES;
    _activeScene = &*guard;
    _reconciler.focusedNodeId = focusedBefore;
    [_reconciler syncFromScene:guard->reader()];
    _activeScene = nullptr;
    _reconciling = NO;
  }
  ++_syncGeneration;
  [self _settleOverlayFocusFrom:focusedBefore];
  [self _drainPendingScrollEvents];
  if (ownFrame) _lastFrameEndNs = nv::host::steady_now_ns();
  [self _armIdlePreallocObserver];
}

- (uint32_t)colorScheme { return _colorScheme; }

#if !TARGET_OS_OSX
- (UIStatusBarStyle)preferredStatusBarStyle {
  switch (_colorScheme) {
    case NV_COLOR_SCHEME_DARK: return UIStatusBarStyleLightContent;
    case NV_COLOR_SCHEME_LIGHT: return UIStatusBarStyleDarkContent;
    default: return UIStatusBarStyleDefault;
  }
}
#endif

/// Records the app's colour scheme, applies the matching interface style to the host root view so
/// native AppKit/UIKit controls and popovers follow dark/light mode (without overriding the window
/// traits that `system-env` reads), and on iOS asks the owning view controller to re-query
/// `preferredStatusBarStyle`.
- (void)_applyColorScheme:(uint32_t)scheme {
  if (scheme == _colorScheme) return;
  _colorScheme = scheme;
  NvPlatformView *rootView = [_adapter nvHostRootView];
#if TARGET_OS_OSX
  if (rootView != nil) {
    NSAppearance *appearance = nil;
    if (scheme == NV_COLOR_SCHEME_DARK) {
      appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    } else if (scheme == NV_COLOR_SCHEME_LIGHT) {
      appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
    }
    if (rootView.appearance != appearance) rootView.appearance = appearance;
  }
#else
  if (rootView != nil) {
    UIUserInterfaceStyle style = UIUserInterfaceStyleUnspecified;
    if (scheme == NV_COLOR_SCHEME_DARK) style = UIUserInterfaceStyleDark;
    else if (scheme == NV_COLOR_SCHEME_LIGHT) style = UIUserInterfaceStyleLight;
    if (rootView.overrideUserInterfaceStyle != style) rootView.overrideUserInterfaceStyle = style;
  }
  for (UIResponder *r = rootView; r != nil; r = r.nextResponder) {
    if ([r isKindOfClass:[UIViewController class]]) {
      [(UIViewController *)r setNeedsStatusBarAppearanceUpdate];
      break;
    }
  }
#endif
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

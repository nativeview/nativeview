#import "HostInternal.h"
#import <nv/apple/value_bridge.h>

#include <nv/host/bound_table.hpp>

#include <algorithm>
#include <cmath>
#include <limits>
#include <string>

@implementation NvAppleComponentHost (Session)

#pragma mark - Tier-2 reload

- (BOOL)reloadDylibAtPath:(NSString *)dylibPath error:(NSError **)error {
  return [self _loadAppModule:dylibPath carryState:_appAttached error:error];  // failure: live app untouched
}

#pragma mark - Pairing

- (BOOL)connectPairedEndpoint:(NSString *)uri token:(NSString *)token surfaceId:(uint32_t)surfaceId error:(NSError **)error {
  // `pair_connect` swaps atomically: on success the runtime has dropped any attached app (so its
  // code may unload); on failure the running app and `_surfaceId` stay untouched.
  if (_session.pair_connect(uri.UTF8String ?: "", token.UTF8String ?: "") != NV_RUNTIME_OK) {
    if (error) {
      const std::string detail = _session.last_error();
      *error = [self _errorWithCode:static_cast<NSInteger>(nv::host::ModuleError::Open)
                        description:[NSString stringWithFormat:@"Pairing with %@ failed: %s", uri, detail.c_str()]];
    }
    return NO;
  }
  _surfaceId = surfaceId;
  _appAttached = NO;
  _pairRequested = YES;
  [self renderFrame];
  return YES;
}

- (void)disconnectPaired {
  if (!_pairRequested) return;
  (void)_session.pair_disconnect();
  _pairRequested = NO;
}

#pragma mark - Frame-0 (ABI v6) & raw NV02 submission

- (BOOL)saveFrame0ToPath:(NSString *)path
              appBuildId:(uint64_t)appBuildId
                 envHash:(uint64_t)envHash
                   error:(NSError **)error {
  if (path.length == 0) {
    if (error) *error = [self _frame0Error:@"Saving Frame-0 failed" status:NV_RUNTIME_INVALID_ARG];
    return NO;
  }
  const NvRuntimeStatus st = _session.save_frame0_file(path.UTF8String ?: "", appBuildId, envHash);
  if (st != NV_RUNTIME_OK) {
    if (error) *error = [self _frame0Error:[NSString stringWithFormat:@"Saving Frame-0 %@ failed", path] status:st];
    return NO;
  }
  return YES;
}

- (BOOL)bootFrame0FromPath:(NSString *)path
                appBuildId:(uint64_t)appBuildId
                   envHash:(uint64_t)envHash
                     error:(NSError **)error {
  if (_appAttached) {
    if (error) *error = [self _frame0Error:@"Cannot boot Frame-0 while an app is attached" status:NV_RUNTIME_BUSY];
    return NO;
  }
  if (path.length == 0) {
    if (error) *error = [self _frame0Error:@"Empty Frame-0 path" status:NV_RUNTIME_INVALID_ARG];
    return NO;
  }
  const NvRuntimeStatus st = _session.boot_frame0_file(path.UTF8String ?: "", appBuildId, envHash);
  if (st != NV_RUNTIME_OK) {
    if (error) *error = [self _frame0Error:[NSString stringWithFormat:@"Booting Frame-0 %@ failed", path] status:st];
    return NO;
  }
  [self renderFrame];
  [self syncNativeViewsFromHost];
  _hasReplayedFrame0 = YES;
  return YES;
}

- (BOOL)bootFrame0FromBytes:(NSData *)envelope
                 appBuildId:(uint64_t)appBuildId
                    envHash:(uint64_t)envHash
                      error:(NSError **)error {
  if (_appAttached) {
    if (error) *error = [self _frame0Error:@"Cannot boot Frame-0 while an app is attached" status:NV_RUNTIME_BUSY];
    return NO;
  }
  if (envelope.length == 0) {
    if (error) *error = [self _frame0Error:@"Empty Frame-0 envelope" status:NV_RUNTIME_INVALID_ARG];
    return NO;
  }
  const std::span<const uint8_t> bytes(static_cast<const uint8_t *>(envelope.bytes), envelope.length);
  const NvRuntimeStatus st = _session.boot_frame0_bytes(bytes, appBuildId, envHash);
  if (st != NV_RUNTIME_OK) {
    if (error) *error = [self _frame0Error:@"Booting Frame-0 bytes failed" status:st];
    return NO;
  }
  [self renderFrame];
  [self syncNativeViewsFromHost];
  _hasReplayedFrame0 = YES;
  return YES;
}

- (BOOL)submitNv02Frame:(NSData *)frame {
  if (_appAttached || frame.length == 0) return NO;
  const std::span<const uint8_t> bytes(static_cast<const uint8_t *>(frame.bytes), frame.length);
  if (_session.submit_nv02(bytes) != NV_RUNTIME_OK) return NO;
  [self renderFrame];
  [self syncNativeViewsFromHost];  // `submit_nv02` publishes immediately; mount it now
  return YES;
}

- (void)setPendingInitialProps:(nullable NSDictionary<NSString *, id> *)props {
  _pendingInitialProps = props.count > 0u ? [props copy] : nil;
}

- (void)_consumePendingInitialProps {
  NSDictionary<NSString *, id> *pending = _pendingInitialProps;
  _pendingInitialProps = nil;
  if (pending.count == 0u) return;
  nv::apple::ValueArena arena;
  const std::vector<NvMapEntry> entries = nv::apple::map_entries_from_dictionary(pending, arena);
  if (entries.empty()) return;
  bool changed = false;
  (void)_session.set_props(entries.data(), static_cast<uint32_t>(entries.size()), &changed);
}

- (BOOL)attachModule:(NvModuleHandle)module
           surfaceId:(uint32_t)surfaceId
          surfaceKey:(NSString *)surfaceKey
        initialProps:(nullable NSData *)initialProps
               error:(NSError **)error {
  const char *keyUtf8 = surfaceKey.UTF8String ?: "";
  std::span<const uint8_t> props_span{};
  if (initialProps.length > 0u) {
    props_span = std::span<const uint8_t>(static_cast<const uint8_t *>(initialProps.bytes),
                                          initialProps.length);
  }
  const NvRuntimeStatus st = _session.attach_module(module, keyUtf8, props_span);
  if (st != NV_RUNTIME_OK) {
    if (error) *error = [self _runtimeError:@"Attaching shared module failed" status:st];
    return NO;
  }
  _surfaceId = surfaceId;
  _appAttached = YES;
  _pairRequested = NO;
  [self _consumePendingInitialProps];
  [self renderFrame];
  return YES;
}

- (BOOL)attachSymbol:(NSString *)symbol surfaceId:(uint32_t)surfaceId error:(NSError **)error {
  if (symbol.length == 0u) {
    if (error) *error = [self _runtimeError:@"Invalid NV symbol" status:NV_RUNTIME_INVALID_ARG];
    return NO;
  }
  // Preserve exact UTF-8 byte length (including any embedded NUL bytes) so `libnv_runtime`
  // rejects embedded NULs and non-`nv_get_interface(_[A-Za-z0-9_]+)?` names deterministically.
  NSData *utf8 = [symbol dataUsingEncoding:NSUTF8StringEncoding];
  if (utf8 == nil || utf8.length == 0u) {
    if (error) *error = [self _runtimeError:@"Invalid NV symbol encoding" status:NV_RUNTIME_INVALID_ARG];
    return NO;
  }
  const std::string_view sym(static_cast<const char *>(utf8.bytes), utf8.length);
  const NvRuntimeStatus st = _session.load_app_module_symbol("", sym, false);
  if (st != NV_RUNTIME_OK) {
    if (error) *error = [self _runtimeError:[NSString stringWithFormat:@"Attaching symbol %@ failed", symbol] status:st];
    return NO;
  }
  _surfaceId = surfaceId;
  _appAttached = YES;
  _pairRequested = NO;
  [self _consumePendingInitialProps];
  [self renderFrame];
  return YES;
}

- (BOOL)applyPropsBytes:(NSData *)nvBinMapBytes {
  if (_reconciling) {
    NSData *copy = [nvBinMapBytes copy];
    [self _deferToNextTurn:^(NvAppleComponentHost *host) { (void)[host applyPropsBytes:copy]; }];
    return YES;
  }
  const std::span<const uint8_t> bytes =
      nvBinMapBytes.length > 0u
          ? std::span<const uint8_t>(static_cast<const uint8_t *>(nvBinMapBytes.bytes), nvBinMapBytes.length)
          : std::span<const uint8_t>();
  if (bytes.empty()) {
    bool changed = false;
    if (_session.set_props(nullptr, 0u, &changed) != NV_RUNTIME_OK) return NO;
    [self renderFrame];
    return YES;
  }
  nv::host::BinReader reader(bytes);
  _propsTree.clear();
  const NvValue root = _propsTree.read_value(reader);
  if (!reader.ok() || !reader.at_end() || root.tag != NV_VAL_MAP ||
      root.data.map_val.len > std::numeric_limits<uint32_t>::max()) {
    _propsTree.clear();
    return NO;
  }
  bool changed = false;
  const NvRuntimeStatus st =
      _session.set_props(root.data.map_val.ptr, static_cast<uint32_t>(root.data.map_val.len), &changed);
  _propsTree.clear();
  if (st != NV_RUNTIME_OK) return NO;
  [self renderFrame];
  return YES;
}

- (BOOL)measureSurfaceWithMinWidth:(CGFloat)minWidth
                         minHeight:(CGFloat)minHeight
                          maxWidth:(CGFloat)maxWidth
                         maxHeight:(CGFloat)maxHeight
                           outSize:(CGSize *)outSize {
  if (outSize == nullptr) return NO;
  if (!_appAttached && !_pairRequested && !_hasReplayedFrame0 && self.nodeCount == 0u) return NO;
  const auto clampMin = [](CGFloat v) -> float {
    constexpr CGFloat kMaxSafeFloat = static_cast<CGFloat>(std::numeric_limits<float>::max()) * 0.5;
    if (!(v > 0.0) || !std::isfinite(v)) return 0.0f;
    return v < kMaxSafeFloat ? static_cast<float>(v) : static_cast<float>(kMaxSafeFloat);
  };
  const auto clampMax = [](CGFloat v) -> float {
    return (v >= 0.0 && std::isfinite(v) && v < static_cast<CGFloat>(std::numeric_limits<float>::max()) * 0.5)
               ? static_cast<float>(v)
               : std::numeric_limits<float>::infinity();
  };
  const float minW = clampMin(minWidth);
  const float minH = clampMin(minHeight);
  const float maxW = std::max(minW, clampMax(maxWidth));
  const float maxH = std::max(minH, clampMax(maxHeight));
  const NvSizeConstraints constraints{minW, minH, maxW, maxH};
  const uint32_t flags =
      NV_MEASURE_FLAG_DRY_RUN |
      ((minW == 0.0f && minH == 0.0f && std::isinf(maxW) && std::isinf(maxH)) ? NV_MEASURE_FLAG_IDEAL : 0u);
  NvSurfaceMeasure measured{};
  if (_session.measure_surface(constraints, flags, &measured) != NV_RUNTIME_OK) return NO;
  if (!std::isfinite(measured.width) || !std::isfinite(measured.height)) return NO;
  if (measured.width < 0.0f || measured.height < 0.0f) return NO;
  *outSize = CGSizeMake(measured.width, measured.height);
  return YES;
}

- (BOOL)measureSurfaceWithMaxWidth:(CGFloat)maxWidth maxHeight:(CGFloat)maxHeight outSize:(CGSize *)outSize {
  const CGFloat effMaxW = maxWidth > 0.0 ? maxWidth : CGFLOAT_MAX;
  const CGFloat effMaxH = maxHeight > 0.0 ? maxHeight : CGFLOAT_MAX;
  return [self measureSurfaceWithMinWidth:0.0 minHeight:0.0 maxWidth:effMaxW maxHeight:effMaxH outSize:outSize];
}

- (void (^)(void))onIntrinsicSizeInvalidated {
  return _onIntrinsicSizeInvalidated;
}

- (void)_syncIntrinsicSizeCallback {
  const BOOL adapterListens = [_adapter respondsToSelector:@selector(nvIntrinsicSizeDidInvalidate)];
  if ((_onIntrinsicSizeInvalidated != nil || adapterListens) && _wakeCtx != nullptr) {
    (void)_session.set_intrinsic_size_invalidated_callback(
        [](void *ctx) {
          NvAppleHostWakeBox *b = (__bridge NvAppleHostWakeBox *)ctx;
          if (b->_intrinsicInvalidationPosted.exchange(true, std::memory_order_acq_rel)) return;
          dispatch_async(dispatch_get_main_queue(), ^{
            b->_intrinsicInvalidationPosted.store(false, std::memory_order_release);
            NvAppleComponentHost *h = b.host;
            if (h == nil) return;
            id<NvAppleComponentViewAdapter> adapter = h->_adapter;
            if ([adapter respondsToSelector:@selector(nvIntrinsicSizeDidInvalidate)]) {
              [adapter nvIntrinsicSizeDidInvalidate];
            }
            if (h.onIntrinsicSizeInvalidated != nil) {
              h.onIntrinsicSizeInvalidated();
            }
          });
        },
        _wakeCtx);
  } else {
    (void)_session.clear_intrinsic_size_invalidated_callback();
  }
}

- (void)setOnIntrinsicSizeInvalidated:(void (^)(void))onIntrinsicSizeInvalidated {
  _onIntrinsicSizeInvalidated = [onIntrinsicSizeInvalidated copy];
  [self _syncIntrinsicSizeCallback];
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
  if (!_tornDown) [self _armIdlePreallocObserver];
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
    [self _disarmIdlePreallocObserver];
    if (_displayLink != nil) return;
    NvAppleHostWakeBox *target = [NvAppleHostWakeBox new];
    target.host = self;
#if !TARGET_OS_OSX
    CADisplayLink *link = [CADisplayLink displayLinkWithTarget:target selector:@selector(onDisplayLink:)];
    if (@available(iOS 15.0, tvOS 15.0, *)) {
      link.preferredFrameRateRange = CAFrameRateRangeMake(80.0f, 120.0f, 120.0f);
    }
    [link addToRunLoop:[NSRunLoop mainRunLoop] forMode:NSRunLoopCommonModes];
    _displayLink = link;
#else
    NSView *root = [_adapter nvHostRootView];
    if (@available(macOS 14.0, *)) {
      if (root.window != nil) {
        CADisplayLink *link = [root displayLinkWithTarget:target selector:@selector(onDisplayLink:)];
        link.preferredFrameRateRange = CAFrameRateRangeMake(80.0f, 120.0f, 120.0f);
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

- (void)_clearVirtualFocus {
  const uint32_t prev = _virtualFocusedNodeId;
  if (prev == 0u) return;
  _virtualFocusedNodeId = 0u;
#if !TARGET_OS_OSX
  if (_trackedFocusedNodeId == prev) _trackedFocusedNodeId = 0u;
#endif
  _keyEvents.clear();
  if (_keyEvents.push_blur(_surfaceId, prev, nv::host::EventFactory::now_us())) {
    [self _dispatchBatch:_keyEvents.batch()];
  }
}

- (void)_pruneStaleVirtualFocus {
  if (_virtualFocusedNodeId == 0u) return;
  bool liveFocusable = false;
  if (auto guard = _session.acquire_scene()) {
    const auto &s = guard->reader();
    const uint32_t idx = nv::host::node_index(_virtualFocusedNodeId);
    const NvNodeRow *row = s.is_live(idx) ? s.row(idx) : nullptr;
    liveFocusable = row != nullptr && row->generation == nv::host::node_generation(_virtualFocusedNodeId) &&
                    s.facts().focusable_at(idx) != 0u;
  }
  if (!liveFocusable) [self _clearVirtualFocus];
}

- (BOOL)_focusVirtualNodeId:(uint32_t)targetId {
  if (targetId == 0u) { [self _clearVirtualFocus]; return NO; }
#if !TARGET_OS_OSX
  // A field tells the app itself that it lost the focus. In a sheet or a popover, it is not in the root view.
  (void)[_reconciler blurNodeId:[_reconciler focusedPluginNodeId]];
#endif
  const uint32_t prev = [self _focusedNodeId];
  NvPlatformView *owner = [_adapter nvHostRootView];
  if (auto guard = _session.acquire_scene()) {
    const nv::host::SceneReader &scene = guard->reader();
    for (uint32_t cur = targetId, hops = 0u; cur != 0u && hops < scene.node_capacity(); ++hops) {
      if (NvPlatformView *v = [_reconciler nativeViewForNodeId:cur]; v != nil) { owner = v; break; }
      const uint32_t idx = nv::host::node_index(cur);
      const NvNodeRow *row = scene.is_live(idx) ? scene.row(idx) : nullptr;
      if (row == nullptr || idx == nv::host::kRootIndex || row->parent == cur) break;
      cur = row->parent;
    }
  }
  _virtualFocusedNodeId = targetId;
  const BOOL wasReconciling = _reconciling;
  _reconciling = YES;
#if TARGET_OS_OSX
  if (owner != nil && owner.window != nil) {
    if (![owner.window makeFirstResponder:owner]) [owner.window makeFirstResponder:[_adapter nvHostRootView]];
  }
#else
  if (owner != nil) (void)[self _makeFirstResponder:owner];
  _trackedFocusedNodeId = targetId;
#endif
  _reconciling = wasReconciling;
  if (prev != targetId) {
    _keyEvents.clear();
    const uint64_t ts = nv::host::EventFactory::now_us();
    if (prev != 0u) (void)_keyEvents.push_blur(_surfaceId, prev, ts);
    (void)_keyEvents.push_focus(_surfaceId, targetId, ts);
    if (!_keyEvents.empty()) [self _dispatchBatch:_keyEvents.batch()];
  }
  return YES;
}

- (BOOL)_focusNodeId:(uint32_t)nodeId {
  NvPlatformView *view = [_reconciler nativeViewForNodeId:nodeId];
  return view != nil ? [self _focusView:view] : [self _focusVirtualNodeId:nodeId];
}

- (void)settleFocusInWindow { [self _settleOverlayFocusFrom:[self _focusedNodeId]]; }

- (BOOL)_scrollNodeLive:(uint32_t)nodeId wantsScrollEvent:(BOOL *_Nullable)outWantsScroll {
  if (outWantsScroll != nullptr) *outWantsScroll = NO;
  auto guard = _session.acquire_scene();
  if (!guard) return NO;
  const nv::host::SceneReader &sr = guard->reader();
  const uint32_t idx = nv::host::node_index(nodeId);
  const NvNodeRow *row = sr.is_live(idx) ? sr.row(idx) : nullptr;
  if (row == nullptr || row->generation != nv::host::node_generation(nodeId)) return NO;
  if (outWantsScroll != nullptr) {
    nv::host::BoundTable scroll;
    scroll.bind(sr, NV_TABLE_SCROLL_DESC);
    const nv::host::RowRef r = scroll.at(idx, *row);
    *outWantsScroll = (r.present() && (r.events(NV_TABLE_SCROLL_EVENTS_WORD) & NV_SCROLL_EVENT_SET_SCROLL) != 0u) ? YES : NO;
  }
  return YES;
}

- (BOOL)_canDispatchScrollKind:(NvScrollEvent)kind nodeId:(uint32_t)nodeId {
  auto guard = _session.acquire_scene();
  if (!guard) return NO;
  const nv::host::SceneReader &sr = guard->reader();
  const uint32_t idx = nv::host::node_index(nodeId);
  const NvNodeRow *row = sr.is_live(idx) ? sr.row(idx) : nullptr;
  if (row == nullptr || row->generation != nv::host::node_generation(nodeId)) return NO;
  if (kind == NV_SCROLL_EVENT_SCROLL) return YES;
  if (kind != NV_SCROLL_EVENT_PREPARE && kind != NV_SCROLL_EVENT_SNAP) return NO;
  if (nv::host::is_subtree_disabled(sr, idx)) return NO;
  nv::host::BoundTable scroll;
  scroll.bind(sr, NV_TABLE_SCROLL_DESC);
  const nv::host::RowRef r = scroll.at(idx, *row);
  if (!r.present()) return NO;
  if (kind == NV_SCROLL_EVENT_PREPARE) {
    return (r.events(NV_TABLE_SCROLL_EVENTS_WORD) & NV_SCROLL_EVENT_SET_PREPARE) != 0u;
  }
  const bool hasSnap = r.boolean(NV_TABLE_SCROLL_PAGING) ||
                       r.bits(NV_TABLE_SCROLL_SCROLL_SNAP_AXIS) != NV_SCROLL_SNAP_AXIS_NONE;
  return hasSnap &&
         (r.events(NV_TABLE_SCROLL_EVENTS_WORD) & NV_SCROLL_EVENT_SET_SNAP) != 0u;
}

static uint32_t nv_apple_leaf_measure_trampoline(void *ctx, const NvLeafMeasureInput *input,
                                                 float *out_w, float *out_h) {
  if (ctx == nullptr || input == nullptr || out_w == nullptr || out_h == nullptr) return 0u;
  @autoreleasepool {
    return static_cast<const nv::apple::ComponentPlugin *>(ctx)->measure_leaf(*input, *out_w, *out_h) ? 1u : 0u;
  }
}

- (BOOL)_registerPluginLeafMeasurer:(std::shared_ptr<nv::apple::ComponentPlugin>)plugin {
  if (plugin == nullptr) return NO;
  const uint64_t key = plugin->table_key();
  auto it = std::find_if(_leafMeasurerPlugins.begin(), _leafMeasurerPlugins.end(),
                         [key](const auto &p) { return p->table_key() == key; });
  auto lazyIt = std::find(_lazyLeafMeasurerKeys.begin(), _lazyLeafMeasurerKeys.end(), key);
  if (!plugin->has_leaf_measurer()) {
    if (it == _leafMeasurerPlugins.end() && lazyIt == _lazyLeafMeasurerKeys.end()) return NO;
    if (_session.clear_leaf_measurer(key) != NV_RUNTIME_OK) return NO;
    if (it != _leafMeasurerPlugins.end()) _leafMeasurerPlugins.erase(it);
    if (lazyIt != _lazyLeafMeasurerKeys.end()) _lazyLeafMeasurerKeys.erase(lazyIt);
    return YES;
  }
  if (_session.set_leaf_measurer(key, &nv_apple_leaf_measure_trampoline, plugin.get()) != NV_RUNTIME_OK) return NO;
  if (lazyIt != _lazyLeafMeasurerKeys.end()) _lazyLeafMeasurerKeys.erase(lazyIt);
  if (it != _leafMeasurerPlugins.end()) *it = std::move(plugin); else _leafMeasurerPlugins.push_back(std::move(plugin));
  return YES;
}

- (BOOL)_registerLazyLeafMeasurer:(uint64_t)key fn:(NvRuntimeMeasureLeafFn _Nullable)fn {
  if (key == 0u) return NO;
  auto it = std::find_if(_leafMeasurerPlugins.begin(), _leafMeasurerPlugins.end(),
                         [key](const auto &p) { return p->table_key() == key; });
  auto lazyIt = std::find(_lazyLeafMeasurerKeys.begin(), _lazyLeafMeasurerKeys.end(), key);
  if (fn == nullptr) {
    if (it == _leafMeasurerPlugins.end() && lazyIt == _lazyLeafMeasurerKeys.end()) return NO;
    if (_session.clear_leaf_measurer(key) != NV_RUNTIME_OK) return NO;
    if (it != _leafMeasurerPlugins.end()) _leafMeasurerPlugins.erase(it);
    if (lazyIt != _lazyLeafMeasurerKeys.end()) _lazyLeafMeasurerKeys.erase(lazyIt);
    return YES;
  }
  if (_session.set_leaf_measurer(key, fn, nullptr) != NV_RUNTIME_OK) return NO;
  if (it != _leafMeasurerPlugins.end()) _leafMeasurerPlugins.erase(it);
  if (lazyIt == _lazyLeafMeasurerKeys.end()) _lazyLeafMeasurerKeys.push_back(key);
  return YES;
}

- (void)_clearPluginLeafMeasurers {
  for (auto &p : _leafMeasurerPlugins) {
    if (_session.clear_leaf_measurer(p->table_key()) != NV_RUNTIME_OK) {
      // Failed to clear (e.g. non-owner thread): leak rather than UAF, matching `_wakeCtx`.
      (void)new std::shared_ptr<nv::apple::ComponentPlugin>(std::move(p));
    }
  }
  _leafMeasurerPlugins.clear();
  for (const uint64_t key : _lazyLeafMeasurerKeys) {
    (void)_session.clear_leaf_measurer(key);
  }
  _lazyLeafMeasurerKeys.clear();
}

@end

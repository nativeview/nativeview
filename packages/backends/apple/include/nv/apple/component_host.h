#pragma once

#import <nv/apple/scene_reconciler.h>

#ifdef __cplusplus
#include <nv/host/owned_events.hpp>
#include <nv/host/scrollbar.hpp>
#endif

NS_ASSUME_NONNULL_BEGIN

/// `NSError.userInfo` key carrying the exact `NvRuntimeStatus` integer (`NSNumber`).
extern NSErrorUserInfoKey const NvAppleRuntimeStatusErrorKey;

/// Shared Apple (iOS & macOS) surface controller over `libnv_runtime`.
///
/// Owns one `nv::host::RuntimeSession` (the runtime hosts the app, reconcile, layout with the
/// native text measurer, and pairing), drives frames from the runtime wake callback, and hands the
/// zero-copy scene to `NvAppleSceneReconciler`, which realizes native views through the adapter.
@interface NvAppleComponentHost : NSObject

@property (nonatomic, readonly) uint32_t surfaceId;
/// Live runtime nodes (`NvRuntimeMetrics.live_nodes`).
@property (nonatomic, readonly) uint32_t nodeCount;
@property (nonatomic, readonly) uint32_t lastReconciledDirtyCount;
@property (nonatomic, readonly) uint32_t lastReconciledRemovedCount;
/// Views only re-placed (geometry moved, content clean) by the last frame.
@property (nonatomic, readonly) uint32_t lastReconciledMovedCount;
@property (nonatomic, readonly) BOOL isAppAttached;
@property (nonatomic, readonly) BOOL isPaired;
@property (nonatomic, readonly) BOOL isPairedConnected;
@property (nonatomic, readonly) BOOL dispatchesSynchronously;
/// `YES` while a native control that people press must stay where it is, because it has not had the event yet: what moves the page,
/// such as a keyboard that goes, waits for the next turn of the main queue.
@property (nonatomic, readonly) BOOL isLayoutHeld;
@property (nonatomic, readonly) BOOL isReconciling;
@property (nonatomic, readonly) BOOL hasReplayedFrame0;

/// The app's colour scheme, the `color_scheme` scene fact of the last frame (`NV_COLOR_SCHEME_*`:
/// `NONE` when the app declares none). Hosts style the system chrome they own from it.
@property (nonatomic, readonly) uint32_t colorScheme;
#if !TARGET_OS_OSX && !TARGET_OS_TV
/// The status bar style for `colorScheme`: light content over a dark app, dark content over a
/// light one, `UIStatusBarStyleDefault` (follows the trait collection) when the app declares none.
/// A view controller hosting the root view returns it from `preferredStatusBarStyle`; the host
/// calls `setNeedsStatusBarAppearanceUpdate` on that controller when it changes.
@property (nonatomic, readonly) UIStatusBarStyle preferredStatusBarStyle;
#endif
/// Raw `libnv_runtime` handle owned by this host (owner thread only; `NULL` after teardown).
@property (nonatomic, readonly, nullable) NvRuntimeHandle runtimeHandle;
/// Optional owner-thread hook invoked immediately before each frame tick.
@property (nonatomic, copy, nullable) void (^onBeforeFrame)(void);
/// Optional owner-thread hook invoked immediately after each frame tick.
@property (nonatomic, copy, nullable) void (^onAfterFrame)(void);

/// `nil` when `libnv_runtime` is not linked or its ABI does not match this build.
- (nullable instancetype)initWithAdapter:(id<NvAppleComponentViewAdapter>)adapter
                             errorDomain:(NSString *)errorDomain
                               surfaceId:(uint32_t)surfaceId NS_DESIGNATED_INITIALIZER;
- (nullable instancetype)initWithAdapter:(id<NvAppleComponentViewAdapter>)adapter
                             errorDomain:(NSString *)errorDomain;
- (instancetype)init NS_UNAVAILABLE;

/// Marks an app attached directly onto `runtimeHandle` by an external controller and renders.
- (void)adoptExternalSurfaceId:(uint32_t)surfaceId attached:(BOOL)attached;

/// The host associated with a platform root view (`RCTNvMacComponentView` / `RCTNvComponentView`).
+ (nullable NvAppleComponentHost *)hostForRootView:(NvPlatformView *)rootView;

- (BOOL)attachInterface:(NvGetInterfaceFn)getInterface surfaceId:(uint32_t)surfaceId;
- (BOOL)loadDylibAtPath:(NSString *)dylibPath surfaceId:(uint32_t)surfaceId error:(NSError *_Nullable *_Nullable)error;

/// Ticks the runtime, reconciles a published frame, and forwards outbound app events.
- (void)renderFrame;
- (void)drainEmittedEvents;

/// Updates surface viewport & scale; returns `YES` when a synchronous `renderFrame` ran.
- (BOOL)updateSurfaceWidth:(float)width height:(float)height scaleFactor:(float)scaleFactor;
/// Intrinsic size: the laid-out root.
- (BOOL)getRootLayoutSize:(CGSize *)outSize;

- (nullable NvPlatformView *)nativeViewForNodeId:(uint32_t)nodeId;
- (uint32_t)nodeIdForNativeView:(NvPlatformView *)view;
/// Refcounted marker for plugins temporarily reparenting a live node view into an OS surface.
- (void)setNodeId:(uint32_t)nodeId externallyHosted:(BOOL)hosted;
/// Deterministically tears down the attached local/paired `RuntimeSession` and native views
/// (idempotent; releases all runtime `HostOpsKeepAlive` leases before host OS modules unregister).
- (void)teardownSession;
- (void)clearNativeNodeViews;
- (void)forceResync;
- (void)syncNativeViewsFromHost;
#ifdef __cplusplus
/// Registers (or replaces by `table_key()`) an opt-in `ComponentPlugin` (`PaintComponent` or
/// `NativeViewComponent`) on this host's reconciler.
- (void)registerTablePlugin:(std::shared_ptr<nv::apple::ComponentPlugin>)plugin;
/// Registers (or replaces by `descriptor.table_key`) a lazy component plugin factory (and optional
/// stateless C leaf measurer) without allocating or loading its Objective-C classes until needed.
- (void)registerLazyTablePlugin:(nv::apple::LazyPluginDescriptor)descriptor;
@property (nonatomic, readonly) NSUInteger registeredPluginCount;
@property (nonatomic, readonly) NSUInteger materializedPluginCount;
#endif
/// Returns the canonical payload of resource `resourceId` matching `expectedKind`, or `nil`.
- (nullable NSData *)resourceBytesForId:(uint32_t)resourceId expectedKind:(uint64_t)expectedKind;

@end

/// Props, input, scroll, drag, and host-event dispatch (`Host+Dispatch.mm`).
@interface NvAppleComponentHost (Dispatch)

/// Forwards props to the app; `NO` when the runtime refused them. Called from a view callback
/// during reconcile, it is deferred to the next main-queue turn and returns `YES` (queued).
- (BOOL)applyPropsDictionary:(NSDictionary<NSString *, id> *)props;
/// Applies one `NV_HOT_PATCH` hot patch; `YES` when it changed the app (or was queued during reconcile).
- (BOOL)applyHotPatch:(NSData *)patch;
- (void)dispatchPressOnNodeId:(uint32_t)nodeId x:(float)x y:(float)y;
/// Feeds one sample of the pointer that opened a menu, and still holds it, to the core scrub state
/// machine (`NV_EVENT_FLAG_SCRUB`): `POINTER_DOWN` starts where it rests, `POINTER_MOVE` highlights
/// `nodeId` (0: over nothing), `POINTER_UP` activates it, `POINTER_CANCEL` ends. `point` may use any
/// fixed coordinate space. Returns the `NV_POINTER_OUTCOME_*` bits (their haptics performed);
/// 0 for a sample that arrives while a frame reconciles, which is delivered on the next turn.
- (uint32_t)dispatchScrub:(NvInteractionEvent)kind
                    nodeId:(uint32_t)nodeId
                     point:(CGPoint)point
                 pointerId:(uint32_t)pointerId
               pointerType:(uint8_t)pointerType
                 timestamp:(NSTimeInterval)timestamp;
- (BOOL)consumeRawPointerRelease;
- (void)dispatchFocusOnNodeId:(uint32_t)nodeId focused:(BOOL)focused;
/// Dispatches a non-bubbling (`NV_EVENT_FLAG_NO_BUBBLE`) custom event (e.g. `"close"`).
- (void)dispatchCustomEvent:(NSString *)name onNodeId:(uint32_t)nodeId;
/// Dispatches a custom event with explicit `NV_EVENT_FLAG_*` flags.
- (void)dispatchCustomEvent:(NSString *)name onNodeId:(uint32_t)nodeId flags:(uint32_t)flags;
/// Dispatches a custom event with optional raw `NvBinValue` payload bytes (`nodeId == 0` targets surface).
- (void)dispatchCustomEvent:(NSString *)name
               payloadBytes:(nullable NSData *)payloadBytes
                   onNodeId:(uint32_t)nodeId
                      flags:(uint32_t)flags;
- (void)dispatchScrollOnNodeId:(uint32_t)nodeId
                             x:(float)x
                             y:(float)y
                  contentWidth:(float)contentWidth
                 contentHeight:(float)contentHeight;
- (void)dispatchScrollSnapOnNodeId:(uint32_t)nodeId
                                 x:(float)x
                                 y:(float)y
                      contentWidth:(float)contentWidth
                     contentHeight:(float)contentHeight;
- (void)dispatchScrollSnapOnNodeId:(uint32_t)nodeId
                                 x:(float)x
                                 y:(float)y
                      contentWidth:(float)contentWidth
                     contentHeight:(float)contentHeight
                  itemIndexPlusOne:(uint32_t)itemIndexPlusOne;
/// Dispatches a speculative `NV_SCROLL_EVENT_PREPARE` lookahead rect when the scroll node
/// subscribes (`NV_SCROLL_EVENT_SET_PREPARE`). Never mutates runtime `scroll_offset`.
- (void)dispatchScrollPrepareOnNodeId:(uint32_t)nodeId
                                    x:(float)x
                                    y:(float)y
                                width:(float)width
                               height:(float)height;
/// Dispatches one typed module-table `NvEvent` (`payloadCount` <= 6) and pumps the runtime.
/// Deferred to the next main-queue turn when invoked during reconcile.
- (void)dispatchTableEvent:(uint32_t)eventId
                  forTable:(uint64_t)tableKey
                    nodeId:(uint32_t)nodeId
                     flags:(uint32_t)flags
                   payload:(nullable const uint32_t *)payloadWords
              payloadCount:(NSUInteger)payloadCount
                     bytes:(nullable NSData *)bytes;
- (BOOL)dispatchExternalDragEvent:(NvDragDropEvent)kind
                           nodeId:(uint32_t)nodeId
                                x:(float)x
                                y:(float)y
                        sessionId:(uint32_t)sessionId
                       dropEffect:(uint8_t)dropEffect
                        filePaths:(nullable NSArray<NSString *> *)filePaths
                             text:(nullable NSString *)text;
/// Enqueues an unsolicited host push event (e.g. `NV_SERVICE_WINDOW` insets) directly into
/// `libnv_runtime` with zero ObjC heap allocations and wakes the runtime.
- (BOOL)pushHostEvent:(uint32_t)eventId
            serviceId:(uint32_t)serviceId
                bytes:(nullable const uint8_t *)bytes
               length:(size_t)length;
#ifdef __cplusplus
/// Dispatches an owned event batch (`nv::host::OwnedEvents`) and pumps the runtime.
/// Deferred to the next main-queue turn when invoked during reconcile.
- (void)dispatchOwnedEvents:(nv::host::OwnedEvents)events;
/// Runs `fn` against the active or acquired `SceneReader`; returns `NO` when no scene is live.
- (BOOL)withSceneReader:(void (^)(const nv::host::SceneReader &scene))fn;
/// Resolves item-level or paging scroll-snap target for `nodeId` against the current scene.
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
                                               forceMandatory:(BOOL)forceMandatory;
/// YES when any snap-aligned child of `nodeId` declares `ScrollSnapStop::Always`.
- (BOOL)scrollNodeHasAlwaysStop:(uint32_t)nodeId;
#endif

@end

/// Dev loop, pairing, and Frame-0 replay (`ComponentHost+Session.mm`).
/// The top layer on the shared `TopLayerPolicy` (`ComponentHost+TopLayer.mm`).
@interface NvAppleComponentHost (TopLayer)
/// A modal top-layer overlay is open (the content is inert).
- (BOOL)hasOpenModalOverlay;
/// The overlay the runtime closes for an unconsumed `Escape` / `GoBack` (0: none).
- (uint32_t)closeRequestTargetNodeId;
/// Forwards a key DOWN (`down`; `NV_EVENT_FLAG_MOD_REPEAT` in `flags` for auto-repeat) or UP to
/// the focused node, else the root: W3C `key` / `code`, the platform `keyCode` and modifier
/// `flags`. For a close-request key (`Escape` / `GoBack`) the runtime sends `close` on an
/// unconsumed first DOWN ([INV:close-request-single-path]) and the result says whether the press
/// is consumed: decided on its first DOWN (an open overlay owns the close request) and kept for
/// its repeats and UP. Other keys return YES iff the runtime reported a non-pass-through
/// disposition (`NV_INPUT_DISPOSITION_CONSUMED*`).
- (BOOL)forwardKey:(NSString *)key
              code:(nullable NSString *)code
           keyCode:(uint32_t)keyCode
             flags:(uint32_t)flags
              down:(BOOL)down;
/// Same as `forwardKey:code:keyCode:flags:down:`, returning the raw `NV_INPUT_DISPOSITION_*`
/// value so native text controls can distinguish `NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT`.
- (uint32_t)forwardKeyWithDisposition:(NSString *)key
                                 code:(nullable NSString *)code
                              keyCode:(uint32_t)keyCode
                                flags:(uint32_t)flags
                                 down:(BOOL)down;
/// Dispatches `InteractionEvent::Paste` to the focused node (or root) and returns raw disposition.
- (uint32_t)forwardPasteText:(nullable NSString *)text
                        html:(nullable NSString *)html
                       flags:(uint32_t)flags;
/// Reads the system pasteboard snapshot and dispatches `InteractionEvent::Paste`; returns YES iff prevented.
- (BOOL)forwardPasteFromPasteboardWithFlags:(uint32_t)flags;
/// True when the active paste target (or enabled ancestor within modal bounds) accepts paste.
- (BOOL)canAcceptPaste;
/// True when a native text-input control owned by this host currently holds OS text focus.
- (BOOL)isNativeTextInputFocused;
/// One whole press of `key` (DOWN then UP), for platform actions without key events
/// (`cancelOperation:`); returns whether it is consumed.
- (BOOL)forwardCloseKeyPress:(NSString *)key;
/// Primary pointer DOWN at viewport `point` (root-view space) over `hitView`: light-dismisses per
/// the shared top-layer policy; returns YES when a modal barrier swallows the press.
- (BOOL)pressTopLayerAtPoint:(CGPoint)point hitView:(nullable NvPlatformView *)hitView;
/// Hardware `Tab` / `Shift+Tab` traversal through the runtime's `FocusTraversalPolicy` (traps
/// inside the topmost modal when one is open, yields with `NO_WRAP` otherwise).
- (BOOL)handleTabKeyReverse:(BOOL)reverse;
- (nullable NvPlatformView *)contentContainerView;
- (nullable NvPlatformView *)overlayContainerView;
@end

@interface NvAppleComponentHost (Session)

/// Queues launch props applied via `set_props` right before the first synchronous `renderFrame`
/// on the next `attachModule:` / `attachSymbol:` / `attachInterface:` / `loadDylibAtPath:`.
- (void)setPendingInitialProps:(nullable NSDictionary<NSString *, id> *)props;

/// Tier-2 hot swap: snapshots app state, attaches the rebuilt dylib, restores state. A failed
/// reload keeps the running app.
- (BOOL)reloadDylibAtPath:(NSString *)dylibPath error:(NSError *_Nullable *_Nullable)error;

/// Thin-client pairing with `nv dev` (`nv://pair?...` / `ws(s)://...`): the runtime replicates the
/// remote scene (reconnect + keyframe recovery) and forwards input upstream.
- (BOOL)connectPairedEndpoint:(NSString *)uri
                        token:(NSString *)token
                    surfaceId:(uint32_t)surfaceId
                        error:(NSError *_Nullable *_Nullable)error;
- (void)disconnectPaired;

/// Atomically persists the active scene as a checksummed ABI v6 `frame0.nv02` file on disk.
- (BOOL)saveFrame0ToPath:(NSString *)path
              appBuildId:(uint64_t)appBuildId
                 envHash:(uint64_t)envHash
                   error:(NSError *_Nullable *_Nullable)error;

/// Validates and boots a persisted ABI v6 `frame0.nv02` file while no app is attached.
- (BOOL)bootFrame0FromPath:(NSString *)path
                appBuildId:(uint64_t)appBuildId
                   envHash:(uint64_t)envHash
                     error:(NSError *_Nullable *_Nullable)error;

/// Validates and boots an in-memory ABI v6 `frame0.nv02` envelope while no app is attached.
- (BOOL)bootFrame0FromBytes:(NSData *)envelope
                 appBuildId:(uint64_t)appBuildId
                    envHash:(uint64_t)envHash
                      error:(NSError *_Nullable *_Nullable)error;

/// Submits a raw `NV02` keyframe or delta frame directly (`submit_nv02`) while no app is attached.
- (BOOL)submitNv02Frame:(NSData *)frame;

/// Attaches this host to a shared `NvModuleHandle` (`rt_module_load`) with its logical `surfaceKey`.
- (BOOL)attachModule:(NvModuleHandle)module
           surfaceId:(uint32_t)surfaceId
          surfaceKey:(NSString *)surfaceKey
        initialProps:(nullable NSData *)initialProps
               error:(NSError *_Nullable *_Nullable)error;
/// Validates `symbol` (`nv_get_interface` or `nv_get_interface_[A-Za-z0-9_]+`) and attaches the
/// exported in-process symbol atomically via `libnv_runtime::load_app_module_symbol`.
- (BOOL)attachSymbol:(NSString *)symbol
           surfaceId:(uint32_t)surfaceId
               error:(NSError *_Nullable *_Nullable)error;
/// Forwards binary `NvBinValue` map bytes straight to `set_props` with zero `NSDictionary` boxing.
- (BOOL)applyPropsBytes:(NSData *)nvBinMapBytes;
/// Measures intrinsic content size via `NV_IFACE_LAYOUT = 2` (`measure_surface`) preserving
/// explicit min/max bounds (`0` is a real zero bound; `INFINITY` / `CGFLOAT_MAX` is unconstrained).
- (BOOL)measureSurfaceWithMinWidth:(CGFloat)minWidth
                         minHeight:(CGFloat)minHeight
                          maxWidth:(CGFloat)maxWidth
                         maxHeight:(CGFloat)maxHeight
                           outSize:(CGSize *)outSize;
/// Convenience wrapper where `<= 0` or `CGFLOAT_MAX` on either axis means unconstrained.
- (BOOL)measureSurfaceWithMaxWidth:(CGFloat)maxWidth maxHeight:(CGFloat)maxHeight outSize:(CGSize *)outSize;
/// Invoked on the main queue whenever `set_intrinsic_size_invalidated_callback` fires.
@property (nonatomic, copy, nullable) void (^onIntrinsicSizeInvalidated)(void);

@end

@interface NvAppleComponentHost (Appearance)

#if TARGET_OS_OSX
/// Shared by the first-frame cache key and the live window environment.
+ (BOOL)isDarkAppearance:(nullable NSAppearance *)appearance;
#else
/// Seeds the window traits before the surface joins its scene.
- (void)syncWindowTraits:(UITraitCollection *)traits;
#endif
@end

@interface NvAppleComponentHost (MemoryPressure)

- (void)notifyMemoryPressure:(NvMemoryPressureLevel)level;
/// Flushes text layout & font caches and forces re-measure/re-render across mounted text,
/// text inputs, and top-layer modals after a live OS Dynamic Type / font-scale change.
- (void)invalidateForDynamicTypeChange;
/// Number of pristine native views currently held in this host's idle preallocation pool.
- (NSUInteger)preallocPoolCount;
/// Runs one bounded main-thread idle preallocation slice (returns count allocated).
- (uint32_t)runIdlePreallocSlice;
/// Immediately drains every preallocated view not yet mounted (returns drained count).
- (NSUInteger)drainPreallocPool;
/// Resumes idle preallocation after a memory-pressure drain/pause and re-arms the idle observer.
- (void)resumePreallocAfterMemoryPressure;

@end

NS_ASSUME_NONNULL_END
#ifdef __cplusplus
namespace nv::apple {
inline void dispatch_control_press(NvAppleComponentHost *_Nullable h, uint32_t id, bool en, CGPoint p) { if (h != nil && id != 0u && en) [h dispatchPressOnNodeId:id x:static_cast<float>(p.x) y:static_cast<float>(p.y)]; }
template <class Rec> inline void dispatch_recognizer_press(NvAppleComponentHost *_Nullable h, uint32_t id, bool en, bool syncing, Rec *_Nonnull r) { if (!syncing && r.view != nil && ![h consumeRawPointerRelease]) { const auto p = [r locationInView:r.view]; dispatch_control_press(h, id, en, CGPointMake(p.x, p.y)); } }
}
#endif
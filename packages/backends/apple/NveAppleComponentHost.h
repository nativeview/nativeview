#pragma once

#import "NveAppleSceneReconciler.h"

NS_ASSUME_NONNULL_BEGIN

/// `NSError.userInfo` key carrying the exact `NveRuntimeStatus` integer (`NSNumber`).
extern NSErrorUserInfoKey const NveAppleRuntimeStatusErrorKey;

/// Shared Apple (iOS & macOS) surface controller over `libnve_runtime`.
///
/// Owns one `nve::host::RuntimeSession` (the runtime hosts the app, reconcile, layout with the
/// native text measurer, and pairing), drives frames from the runtime wake callback, and hands the
/// zero-copy scene to `NveAppleSceneReconciler`, which realizes native views through the adapter.
@interface NveAppleComponentHost : NSObject

@property (nonatomic, readonly) uint32_t surfaceId;
/// Live runtime nodes (`NveRuntimeMetrics.live_nodes`).
@property (nonatomic, readonly) uint32_t nodeCount;
@property (nonatomic, readonly) uint32_t lastReconciledDirtyCount;
@property (nonatomic, readonly) uint32_t lastReconciledRemovedCount;
/// Views only re-placed (geometry moved, content clean) by the last frame.
@property (nonatomic, readonly) uint32_t lastReconciledMovedCount;
@property (nonatomic, readonly) BOOL isAppAttached;
@property (nonatomic, readonly) BOOL isPaired;
@property (nonatomic, readonly) BOOL isPairedConnected;
@property (nonatomic, readonly) BOOL hasReplayedFrame0;

/// `nil` when `libnve_runtime` is not linked or its ABI does not match this build.
- (nullable instancetype)initWithAdapter:(id<NveAppleComponentViewAdapter>)adapter
                             errorDomain:(NSString *)errorDomain NS_DESIGNATED_INITIALIZER;
- (instancetype)init NS_UNAVAILABLE;

/// The host associated with a platform root view (`RCTNveMacComponentView` / `RCTNveComponentView`).
+ (nullable NveAppleComponentHost *)hostForRootView:(NvePlatformView *)rootView;

- (BOOL)attachInterface:(NveGetInterfaceFn)getInterface surfaceId:(uint32_t)surfaceId;
- (BOOL)loadDylibAtPath:(NSString *)dylibPath surfaceId:(uint32_t)surfaceId error:(NSError *_Nullable *_Nullable)error;

/// Forwards props to the app; `NO` when the runtime refused them. Called from a view callback
/// during reconcile, it is deferred to the next main-queue turn and returns `YES` (queued).
- (BOOL)applyPropsDictionary:(NSDictionary<NSString *, id> *)props;
/// Applies one `NVE_HOT_PATCH` hot patch; `YES` when it changed the app (or was queued during reconcile).
- (BOOL)applyHotPatch:(NSData *)patch;
/// Ticks the runtime, reconciles a published frame, and forwards outbound app events.
- (void)renderFrame;
- (void)drainEmittedEvents;
- (void)dispatchPressOnNodeId:(uint32_t)nodeId x:(float)x y:(float)y;
- (void)dispatchTextChangeOnNodeId:(uint32_t)nodeId text:(NSString *)text;
- (void)dispatchSubmitOnNodeId:(uint32_t)nodeId text:(NSString *)text;
- (void)dispatchCompositionStartOnNodeId:(uint32_t)nodeId text:(NSString *)text;
- (void)dispatchCompositionUpdateOnNodeId:(uint32_t)nodeId text:(NSString *)text;
- (void)dispatchCompositionEndOnNodeId:(uint32_t)nodeId text:(NSString *)text;
- (void)dispatchFocusOnNodeId:(uint32_t)nodeId focused:(BOOL)focused;
/// Dispatches a non-bubbling (`NVE_EVENT_FLAG_NO_BUBBLE`) custom event (e.g. `"close"`).
- (void)dispatchCustomEvent:(NSString *)name onNodeId:(uint32_t)nodeId;
/// Dispatches a custom event with explicit `NVE_EVENT_FLAG_*` flags.
- (void)dispatchCustomEvent:(NSString *)name onNodeId:(uint32_t)nodeId flags:(uint32_t)flags;
/// Dispatches a custom event with optional raw `NveBinValue` payload bytes (`nodeId == 0` targets surface).
- (void)dispatchCustomEvent:(NSString *)name
               payloadBytes:(nullable NSData *)payloadBytes
                   onNodeId:(uint32_t)nodeId
                      flags:(uint32_t)flags;
- (void)dispatchScrollOnNodeId:(uint32_t)nodeId
                             x:(float)x
                             y:(float)y
                  contentWidth:(float)contentWidth
                 contentHeight:(float)contentHeight;
/// Dispatches one typed module-table `NveEvent` (`payloadCount` <= 6) and pumps the runtime.
/// Deferred to the next main-queue turn when invoked during reconcile.
- (void)dispatchTableEvent:(uint32_t)eventId
                  forTable:(uint64_t)tableKey
                    nodeId:(uint32_t)nodeId
                     flags:(uint32_t)flags
                   payload:(nullable const uint32_t *)payloadWords
              payloadCount:(NSUInteger)payloadCount
                     bytes:(nullable NSData *)bytes;
- (BOOL)dispatchExternalDragEvent:(NveDragDropEvent)kind
                           nodeId:(uint32_t)nodeId
                                x:(float)x
                                y:(float)y
                        sessionId:(uint32_t)sessionId
                       dropEffect:(uint8_t)dropEffect
                        filePaths:(nullable NSArray<NSString *> *)filePaths
                             text:(nullable NSString *)text;

/// Enqueues an unsolicited host push event (e.g. `NVE_SERVICE_WINDOW` insets) directly into
/// `libnve_runtime` with zero ObjC heap allocations and wakes the runtime.
- (BOOL)pushHostEvent:(uint32_t)eventId
            serviceId:(uint32_t)serviceId
                bytes:(nullable const uint8_t *)bytes
               length:(size_t)length;

- (void)updateSurfaceWidth:(float)width height:(float)height scaleFactor:(float)scaleFactor;
/// Intrinsic size: the laid-out root.
- (BOOL)getRootLayoutSize:(CGSize *)outSize;

- (nullable NvePlatformView *)nativeViewForNodeId:(uint32_t)nodeId;
- (uint32_t)nodeIdForNativeView:(NvePlatformView *)view;
/// Deterministically tears down the attached local/paired `RuntimeSession` and native views
/// (idempotent; releases all runtime `HostOpsKeepAlive` leases before host OS modules unregister).
- (void)teardownSession;
- (void)clearNativeNodeViews;
- (void)notifyMemoryPressure:(NveMemoryPressureLevel)level;
- (void)forceResync;
- (void)syncNativeViewsFromHost;
#ifdef __cplusplus
/// Registers (or replaces by `table_key()`) an opt-in `ComponentPlugin` (`PaintComponent` or
/// `NativeViewComponent`) on this host's reconciler.
- (void)registerTablePlugin:(std::shared_ptr<nve::apple::ComponentPlugin>)plugin;
#endif
/// Returns the canonical payload of resource `resourceId` matching `expectedKind`, or `nil`.
- (nullable NSData *)resourceBytesForId:(uint32_t)resourceId expectedKind:(uint64_t)expectedKind;

@end

/// Dev loop, pairing, Frame-0 replay, and controlled-text IME state (`NveAppleComponentHost+Session.mm`).
/// The top layer on the shared `TopLayerPolicy` (`NveAppleComponentHost+TopLayer.mm`).
@interface NveAppleComponentHost (TopLayer)
/// A modal top-layer overlay is open (the content is inert).
- (BOOL)hasOpenModalOverlay;
/// The overlay the runtime closes for an unconsumed `Escape` / `GoBack` (0: none).
- (uint32_t)closeRequestTargetNodeId;
/// Forwards a DOWN (`down`; `repeat` for auto-repeat) or UP of close-request key `key` (`Escape` /
/// `GoBack`) as a plain key to the focused node, else the root, like any key: the runtime sends
/// `close` for an unconsumed first DOWN ([INV:close-request-single-path]). Returns whether the
/// event is consumed: decided on the press's first DOWN (an open overlay owns the close request)
/// and kept for its repeats and UP. Other keys are not forwarded and never consumed.
- (BOOL)forwardCloseKey:(NSString *)key down:(BOOL)down repeat:(BOOL)repeat;
/// One whole press of `key` (DOWN then UP), for platform actions without key events
/// (`cancelOperation:`); returns whether it is consumed.
- (BOOL)forwardCloseKeyPress:(NSString *)key;
/// Primary pointer DOWN at viewport `point` (root-view space) over `hitView`: light-dismisses per
/// the shared top-layer policy; returns YES when a modal barrier swallows the press.
- (BOOL)pressTopLayerAtPoint:(CGPoint)point hitView:(nullable NvePlatformView *)hitView;
- (nullable NvePlatformView *)contentContainerView;
- (nullable NvePlatformView *)overlayContainerView;
@end

@interface NveAppleComponentHost (Session)

/// Controlled-text + IME helpers backed by `nve::host::ControlledText` (shared by AppKit & UIKit).
- (BOOL)shouldApplyAppText:(NSString *)value
                  toNodeId:(uint32_t)nodeId
                 shownText:(NSString *)shown
             hasMarkedText:(BOOL)hasMarkedText;
- (void)handleTextInputEditOnNodeId:(uint32_t)nodeId
                               text:(NSString *)text
                      hasMarkedText:(BOOL)hasMarkedText
                         markedText:(nullable NSString *)markedText
                          writeBack:(void (^)(NSString *nextText))writeBack;
- (void)handleTextInputFocusOnNodeId:(uint32_t)nodeId focused:(BOOL)focused;
- (BOOL)handleTextInputSubmitOnNodeId:(uint32_t)nodeId text:(NSString *)text hasMarkedText:(BOOL)hasMarkedText;
- (void)clearTextInputStateForNodeId:(uint32_t)nodeId;
- (nullable NSString *)textInputValueForNodeId:(uint32_t)nodeId;
- (void)setTextInputMaxLength:(uint32_t)maxLength forNodeId:(uint32_t)nodeId;
- (BOOL)isTextInputComposingForNodeId:(uint32_t)nodeId;

/// Tier-2 hot swap: snapshots app state, attaches the rebuilt dylib, restores state. A failed
/// reload keeps the running app.
- (BOOL)reloadDylibAtPath:(NSString *)dylibPath error:(NSError *_Nullable *_Nullable)error;

/// Thin-client pairing with `nve dev` (`nve://pair?...` / `ws(s)://...`): the runtime replicates the
/// remote scene (reconnect + keyframe recovery) and forwards input upstream.
- (BOOL)connectPairedEndpoint:(NSString *)uri
                        token:(NSString *)token
                    surfaceId:(uint32_t)surfaceId
                        error:(NSError *_Nullable *_Nullable)error;
- (void)disconnectPaired;

/// Atomically persists the active scene as a checksummed ABI v6 `frame0.nve2` file on disk.
- (BOOL)saveFrame0ToPath:(NSString *)path
              appBuildId:(uint64_t)appBuildId
                 envHash:(uint64_t)envHash
                   error:(NSError *_Nullable *_Nullable)error;

/// Validates and boots a persisted ABI v6 `frame0.nve2` file while no app is attached.
- (BOOL)bootFrame0FromPath:(NSString *)path
                appBuildId:(uint64_t)appBuildId
                   envHash:(uint64_t)envHash
                     error:(NSError *_Nullable *_Nullable)error;

/// Validates and boots an in-memory ABI v6 `frame0.nve2` envelope while no app is attached.
- (BOOL)bootFrame0FromBytes:(NSData *)envelope
                 appBuildId:(uint64_t)appBuildId
                    envHash:(uint64_t)envHash
                      error:(NSError *_Nullable *_Nullable)error;

/// Submits a raw `NVE2` keyframe or delta frame directly (`submit_nve2`) while no app is attached.
- (BOOL)submitNve2Frame:(NSData *)frame;

/// Attaches this host to a shared `NveModuleHandle` (`rt_module_load`) with its logical `surfaceKey`.
- (BOOL)attachModule:(NveModuleHandle)module
           surfaceId:(uint32_t)surfaceId
          surfaceKey:(NSString *)surfaceKey
        initialProps:(nullable NSData *)initialProps
               error:(NSError *_Nullable *_Nullable)error;
/// Validates `symbol` (`nve_get_interface` or `nve_get_interface_[A-Za-z0-9_]+`) and attaches the
/// exported in-process symbol atomically via `libnve_runtime::load_app_module_symbol`.
- (BOOL)attachSymbol:(NSString *)symbol
           surfaceId:(uint32_t)surfaceId
               error:(NSError *_Nullable *_Nullable)error;
/// Forwards binary `NveBinValue` map bytes straight to `set_props` with zero `NSDictionary` boxing.
- (BOOL)applyPropsBytes:(NSData *)nveBinMapBytes;
/// Measures intrinsic content size via `NVE_IFACE_LAYOUT = 2` (`measure_surface`); accepts `>= 0`
/// dimensions for a live surface and returns `NO` when no app/scene is mounted or measure fails.
- (BOOL)measureSurfaceWithMaxWidth:(CGFloat)maxWidth maxHeight:(CGFloat)maxHeight outSize:(CGSize *)outSize;
/// Invoked on the main queue whenever `set_intrinsic_size_invalidated_callback` fires.
@property (nonatomic, copy, nullable) void (^onIntrinsicSizeInvalidated)(void);

@end

NS_ASSUME_NONNULL_END
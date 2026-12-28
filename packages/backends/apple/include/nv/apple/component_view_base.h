#pragma once

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
typedef NSView NvAppleBasePlatformView;
#else
#import <UIKit/UIKit.h>
typedef UIView NvAppleBasePlatformView;
#endif

// React Native Fabric glue stays opt-in (`NV_WITH_RN_FABRIC`) so it can move into
// `packages/modules/react-native-fabric` without touching the runtime host path.
#if defined(NV_WITH_RN_FABRIC) && NV_WITH_RN_FABRIC
#import <React/RCTViewComponentView.h>
#define NV_APPLE_COMPONENT_BASE_CLASS RCTViewComponentView
#elif TARGET_OS_OSX
#define NV_APPLE_COMPONENT_BASE_CLASS NSView
#else
#define NV_APPLE_COMPONENT_BASE_CLASS UIView
#endif

#define NV_DETAIL_USE_CLANG_CNVABI_MODULE 0
#if defined(__clang__)
#if defined(__has_feature) && defined(__has_include)
#if __has_feature(modules) && !__has_include(<nv/generated/nv_runtime_abi.generated.h>)
#undef NV_DETAIL_USE_CLANG_CNVABI_MODULE
#define NV_DETAIL_USE_CLANG_CNVABI_MODULE 1
#endif
#endif
#endif
#if NV_DETAIL_USE_CLANG_CNVABI_MODULE
#pragma clang module import CNvAbi
#else
#include <nv/generated/nv_runtime_abi.generated.h>
#endif
#undef NV_DETAIL_USE_CLANG_CNVABI_MODULE

#if defined(__cplusplus) && __has_include(<nv/apple/scene_reconciler.h>)
#import <nv/apple/scene_reconciler.h>
#endif

NS_ASSUME_NONNULL_BEGIN

@class NvAppleComponentHost;

/// Fired for every outbound app event (`drain_emitted_events`).
typedef void (^NvAppleEventHandler)(NSString *eventName, NSDictionary<NSString *, id> *payload);
/// Fired for every outbound app event with raw `NvBinValue` (or event arena) payload bytes.
typedef void (^NvAppleBinaryEventHandler)(NSString *eventName, NSData *payloadBytes);

/// Box view of a plain `nv` node (flipped on macOS). Hit-tests like CSS: content overflowing its
/// box stays hittable unless the node clips it (`overflow` other than `visible`, mirrored as
/// `layer.masksToBounds`), and a point outside its own box never hits the view itself. On macOS
/// it takes the first click of an inactive window, so one click both activates and presses.
@interface NvAppleContainerView : NvAppleBasePlatformView
/// Node of this view, for views the reconciler does not key by node (scroll document views) and focus forwarding.
@property (nonatomic, assign) uint32_t nvNodeId;
/// Owning component host notified on focus / blur transitions.
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
/// The node takes keyboard focus (an enabled focusable, tab stop or press target): on macOS the
/// view accepts first responder and joins the key-view loop, so its keys reach the runtime.
@property (nonatomic, assign) BOOL nvFocusable;
/// `Interaction.keep_focus_on_press`: on macOS a mouse press never makes the view first
/// responder (focus stays where it is, e.g. in an editor), while Tab and programmatic focus still can.
@property (nonatomic, assign) BOOL nvKeepFocusOnPress;
@property (nonatomic, assign) BOOL nvVisibilityHidden;
@property (nonatomic, assign) BOOL nvPointerEventsNone;
@property (nonatomic, assign) BOOL nvHasClipPath;
@property (nonatomic, assign) BOOL nvHasBoxShape;
@property (nonatomic, assign) uint8_t nvHitOutsetTop;
@property (nonatomic, assign) uint8_t nvHitOutsetRight;
@property (nonatomic, assign) uint8_t nvHitOutsetBottom;
@property (nonatomic, assign) uint8_t nvHitOutsetLeft;
@end

/// Shared iOS & macOS view hosting one runtime surface through `NvAppleComponentHost`.
///
/// `NvUiKitSurfaceView` (UIKit) and `NvAppKitSurfaceView` (AppKit) subclass it and implement
/// the platform view factory / updater and input glue.
@interface NvAppleComponentViewBase : NV_APPLE_COMPONENT_BASE_CLASS

/// `nil` when `libnv_runtime` is not linked into the process.
@property (nonatomic, strong, readonly, nullable) NvAppleComponentHost *nvHost;
@property (nonatomic, copy, nullable) NvAppleEventHandler onNvEvent;
/// Raw binary outbound event callback (`NvBinValue` payload bytes; zero `NSDictionary` boxing).
@property (nonatomic, copy, nullable) NvAppleBinaryEventHandler onNvEventBytes;
/// Invoked on the main queue whenever the runtime invalidates intrinsic surface dimensions
/// (in addition to calling `invalidateIntrinsicContentSize`).
@property (nonatomic, copy, nullable) void (^onNvIntrinsicSizeInvalidated)(void);
/// Invoked when an `Escape` / `cancelOperation:` press is not consumed by any in-surface overlay.
@property (nonatomic, copy, nullable) void (^onUnconsumedEscape)(void);
@property (nonatomic, readonly) uint32_t nvSurfaceId;
@property (nonatomic, readonly) uint32_t nvNodeCount;
@property (nonatomic, readonly) uint32_t nvLastReconciledDirtyCount;
@property (nonatomic, readonly) uint32_t nvLastReconciledRemovedCount;
@property (nonatomic, readonly) BOOL isPaired;
@property (nonatomic, readonly) BOOL isPairedConnected;
#if !TARGET_OS_OSX
/// Bottom keyboard resize inset (logical pt) applied in `KeyboardMode::Resize` through
/// `propagateBoundsToNvHost` so rotations, `layoutSubviews`, and scale changes preserve resize.
@property (nonatomic, assign) CGFloat nvKeyboardResizeInset;
/// Resets `nvKeyboardResizeInset` to `0` during teardown without synchronously propagating bounds.
- (void)nvResetKeyboardResizeInsetSilently;
#endif
@property (nonatomic, readonly) BOOL hasReplayedFrame0;

/// Attach a statically linked app entry point (`nv_get_interface`).
- (BOOL)attachNvInterface:(NvGetInterfaceFn)getInterface surfaceId:(uint32_t)surfaceId;
/// Validates `symbol` (`nv_get_interface` or `nv_get_interface_[A-Za-z0-9_]+`) and attaches the
/// exported in-process entry point via `libnv_runtime::load_app_module_symbol`.
- (BOOL)attachNvSymbol:(NSString *)symbol surfaceId:(uint32_t)surfaceId;
/// Validates `symbol` and attaches it via `libnv_runtime`, populating `error` on failure.
- (BOOL)attachNvSymbol:(NSString *)symbol surfaceId:(uint32_t)surfaceId error:(NSError *_Nullable *_Nullable)error;
/// `dlopen` an app `cdylib` exporting `nv_get_interface`.
- (BOOL)loadNvDylibAtPath:(NSString *)dylibPath surfaceId:(uint32_t)surfaceId error:(NSError *_Nullable *_Nullable)error;
/// Tier-2 reload preserving app state (`snapshot_state` / `restore_state`).
- (BOOL)reloadNvDylibAtPath:(NSString *)dylibPath error:(NSError *_Nullable *_Nullable)error;
/// Thin-client pairing with `nv dev` through the runtime (`pair_connect`).
- (BOOL)connectPairedEndpoint:(NSString *)uri
                        token:(NSString *)token
                    surfaceId:(uint32_t)surfaceId
                        error:(NSError *_Nullable *_Nullable)error;
- (void)disconnectPaired;
/// Deterministically destroys the underlying `RuntimeSession` and drops all Direct-FFI host leases.
- (void)teardownNvSession;
/// Atomically persists the active scene as an ABI v6 `frame0.nv02` file.
- (BOOL)saveFrame0ToPath:(NSString *)path
              appBuildId:(uint64_t)appBuildId
                 envHash:(uint64_t)envHash
                   error:(NSError *_Nullable *_Nullable)error;
/// Boots a persisted ABI v6 `frame0.nv02` file immediately while no app is attached.
- (BOOL)bootFrame0FromPath:(NSString *)path
                appBuildId:(uint64_t)appBuildId
                   envHash:(uint64_t)envHash
                     error:(NSError *_Nullable *_Nullable)error;
/// Boots an in-memory ABI v6 `frame0.nv02` envelope immediately while no app is attached.
- (BOOL)bootFrame0FromBytes:(NSData *)envelope
                 appBuildId:(uint64_t)appBuildId
                    envHash:(uint64_t)envHash
                      error:(NSError *_Nullable *_Nullable)error;
/// Queues launch props applied right before the first synchronous frame on the next attach.
- (void)setPendingInitialProps:(nullable NSDictionary<NSString *, id> *)props;
/// Props from an `NSDictionary` (`set_props`).
- (BOOL)applyPropsDictionary:(NSDictionary<NSString *, id> *)props;
/// Props from raw `NvBinValue` map bytes (`set_props`; zero `NSDictionary` boxing).
- (BOOL)applyNvPropsBytes:(NSData *)nvBinMapBytes;
/// Dispatches a named `nv.custom` event with optional raw `NvBinValue` payload bytes.
- (void)dispatchNvCustomEvent:(NSString *)eventName payloadBytes:(nullable NSData *)payloadBytes;
/// Dry-run intrinsic measurement via `NV_IFACE_LAYOUT::measure_surface` preserving exact and zero
/// constraints (`0` is a real zero bound; `INFINITY` / `CGFLOAT_MAX` on max means unconstrained).
- (BOOL)measureNvSurfaceWithMinWidth:(CGFloat)minWidth
                           minHeight:(CGFloat)minHeight
                            maxWidth:(CGFloat)maxWidth
                           maxHeight:(CGFloat)maxHeight
                             outSize:(CGSize *)outSize;
/// Dry-run intrinsic measurement via `NV_IFACE_LAYOUT::measure_surface` (`0` or `CGFLOAT_MAX`
/// on either axis means unconstrained). Writes `*outSize` (`>= 0` on both axes, preserving valid
/// collapsed `(w, 0)` / `(0, 0)` surfaces) and returns `NO` when unavailable.
- (BOOL)measureNvSurfaceWithMaxWidth:(CGFloat)maxWidth maxHeight:(CGFloat)maxHeight outSize:(CGSize *)outSize;
/// Convenience wrapper returning `UIViewNoIntrinsicMetric` / `NSViewNoIntrinsicMetric` on both
/// axes when unavailable.
- (CGSize)measureNvSurfaceWithMaxWidth:(CGFloat)maxWidth maxHeight:(CGFloat)maxHeight;
/// Ticks, reconciles native views, and flushes outbound events.
- (void)renderNvFrame;
- (void)drainNvEmittedEvents;
- (void)simulatePressOnNodeId:(uint32_t)nodeId atPoint:(CGPoint)point;
- (nullable NvAppleBasePlatformView *)nativeViewForNodeId:(uint32_t)nodeId;
#if defined(__cplusplus) && __has_include(<nv/apple/scene_reconciler.h>)
/// Registers (or replaces by `table_key()`) an opt-in `ComponentPlugin` (`PaintComponent` or
/// `NativeViewComponent`) on `self.nvHost`.
- (void)registerTablePlugin:(std::shared_ptr<nv::apple::ComponentPlugin>)plugin;
/// Registers (or replaces by `descriptor.table_key`) a lazy component plugin factory on `self.nvHost`.
- (void)registerLazyTablePlugin:(nv::apple::LazyPluginDescriptor)descriptor;
#endif

/// Override points.
- (NSString *)nvErrorDomain;
- (uint32_t)nvInitialSurfaceId;
- (CGSize)nvDefaultSurfaceSize;
- (CGFloat)nvCurrentDisplayScale;
- (BOOL)propagateBoundsToNvHost;
/// Codegen-generated subclasses return their statically linked `nv_get_interface` (or `NULL`).
- (nullable NvGetInterfaceFn)defaultNvGetInterface;
/// Codegen-generated subclasses forward events into typed Fabric emitters; default: `onNvEvent`.
- (void)handleNvEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload;
/// Binary outbound event override point; default forwards to `onNvEventBytes`.
- (void)handleNvEvent:(NSString *)eventName payloadBytes:(NSData *)payloadBytes;

@end

#if defined(__cplusplus) && __has_include(<nv/apple/scene_reconciler.h>)
/// The base view is the `NvAppleComponentHost` adapter; subclasses override the factory /
/// updater and call `super` for the shared layer style + accessibility.
@interface NvAppleComponentViewBase (NvAdapter) <NvAppleComponentViewAdapter>
@end

namespace nv::apple {

/// Whether `view` clips its subviews' hit-testing, exactly as it clips their painting.
[[nodiscard]] inline bool clips_overflow(NvAppleBasePlatformView *_Nonnull view) {
  return view.layer.masksToBounds;
}

/// Walks `parent.subviews` topmost-first, returning the topmost exact-box hit immediately and
/// recording the topmost `hit_outset` candidate into `*outset` when no exact hit matched.
#if TARGET_OS_OSX
NvAppleBasePlatformView *_Nullable hit_test_subviews(NvAppleBasePlatformView *_Nonnull parent,
                                                     NSPoint local,
                                                     NvAppleBasePlatformView *_Nullable *_Nonnull outset);
#else
NvAppleBasePlatformView *_Nullable hit_test_subviews(NvAppleBasePlatformView *_Nonnull parent,
                                                     CGPoint local,
                                                     UIEvent *_Nullable event,
                                                     NvAppleBasePlatformView *_Nullable *_Nonnull outset);
#endif

/// Forwards a native focus/blur transition when `ok && nodeId != 0` and `host` is not reconciling.
BOOL notify_responder_focus(BOOL ok, NvAppleComponentHost *_Nullable host, uint32_t nodeId, BOOL focused);

}  // namespace nv::apple
#endif

NS_ASSUME_NONNULL_END
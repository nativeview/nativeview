#pragma once

#import <nv/apple/docked_sheet.h>
#import <nv/apple/table_plugin.h>
#import <nv/apple/top_layer.h>
#import <nv/apple/zoom_transition.h>

#ifdef __cplusplus
#include <nv/host/top_layer_policy.hpp>
#include <optional>
#endif

NS_ASSUME_NONNULL_BEGIN

@class NvAppleOverlayContainerView;

/// Thin UIKit / AppKit adapter consumed by `NvAppleSceneReconciler` and `NvAppleComponentHost`.
@protocol NvAppleComponentViewAdapter <NSObject>

/// Container every runtime root view mounts into.
- (NvPlatformView *)nvHostRootView;
- (void)nvEmitEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload;
/// Creates the platform view realizing `node.kind` (label, scroll view, container).
- (NvPlatformView *)nvCreateNativeViewForNode:(const nv::apple::NodeView &)node;
/// Applies content, style, and semantics.
- (void)nvUpdateNativeView:(NvPlatformView *)view
                    forNode:(const nv::apple::NodeView &)node;

@optional
/// Invoked for every outbound app event with its raw `NvBinValue` (or event arena) payload bytes.
- (void)nvEmitEvent:(NSString *)eventName payloadBytes:(NSData *)payloadBytes;
/// Fast-path query: return `NO` when no dictionary event consumer is active so `drainEmittedEvents`
/// skips `NSDictionary` boxing. Default (when unimplemented): `YES`.
- (BOOL)nvWantsEventPayloadDictionary;
/// Fast-path query: return `NO` when no binary event consumer is active so `drainEmittedEvents`
/// skips copying `NSData`. Default (when unimplemented): `respondsToSelector:@selector(nvEmitEvent:payloadBytes:)`.
- (BOOL)nvWantsEventPayloadBytes;
/// Invoked on the main queue whenever `set_intrinsic_size_invalidated_callback` fires.
- (void)nvIntrinsicSizeDidInvalidate;
/// Invoked right before a managed native view is removed and released.
- (void)nvWillDestroyNativeView:(NvPlatformView *)view forNodeId:(uint32_t)nodeId;
/// Container override for mounting children (e.g. AppKit `NSScrollView.documentView`).
- (NvPlatformView *)nvChildContainerForParentView:(NvPlatformView *)parentView;
/// Syncs the host's `NvAppleNodePressRecognizer` (and UIKit `tag`/`userInteractionEnabled`) on a
/// `NativeViewComponent` view that opts in via `uses_host_press_recognizer()`.
- (void)nvSyncPressRecognizerForPluginView:(NvPlatformView *)view
                                    nodeId:(uint32_t)nodeId
                               interactive:(BOOL)interactive;
/// Content size of a scroll node after its children were laid out.
- (void)nvUpdateScrollView:(NvPlatformView *)scrollView contentSize:(CGSize)contentSize;
/// Runtime scroll offset (programmatic `requested_scroll_seq` when `explicitSeek` is YES, or
/// Layer-1 scroll anchoring when NO — hosts must not abort live out-of-bounds rubber-band on NO).
/// Returns `YES` when applied (or already within tolerance), `NO` when deferred.
- (BOOL)nvUpdateScrollView:(NvPlatformView *)scrollView
              contentOffset:(CGPoint)contentOffset
               explicitSeek:(BOOL)explicitSeek;

@end

/// Apple adapter of host-cxx's `RetainedTree` over the zero-copy runtime scene: one retained
/// native view per live node, O(changed) per frame (removed, dirty, moved — geometry only — and the
/// clean views whose resource bytes were rewritten), inherited typography cascades, subviews in
/// paint order (scene order by `z_index`), scroll content sizes, and opt-in `PaintComponent` /
/// `NativeViewComponent` module views with exact-once command dispatch.
@interface NvAppleSceneReconciler : NSObject

/// Weak back-reference to the owning `NvAppleComponentHost` (handed to `NativeViewComponent` callbacks).
@property (nonatomic, weak, nullable) NvAppleComponentHost *componentHost;
/// Views (re)applied by the last sync (`update`s), geometry-only moves, and removals.
@property (nonatomic, readonly) uint32_t lastReconciledDirtyCount;
@property (nonatomic, readonly) uint32_t lastReconciledMovedCount;
@property (nonatomic, readonly) uint32_t lastReconciledRemovedCount;
@property (nonatomic, readonly) NSUInteger mountedViewCount;
@property (nonatomic, readonly) NSUInteger realizedViewCount;
@property (nonatomic, assign) uint32_t focusedNodeId;
@property (nonatomic, readonly) NSUInteger preallocPoolCount;
@property (nonatomic, readonly) BOOL needsIdlePrealloc;
@property (nonatomic, readonly, nullable) NvPlatformView *contentContainerView;
@property (nonatomic, readonly, nullable) NvAppleOverlayContainerView *overlayContainerView;

- (instancetype)initWithAdapter:(id<NvAppleComponentViewAdapter>)adapter
                      resources:(NvAppleResourceProvider)resources NS_DESIGNATED_INITIALIZER;
- (instancetype)init NS_UNAVAILABLE;

- (nullable NvPlatformView *)nativeViewForNodeId:(uint32_t)nodeId;
- (uint32_t)nodeIdForNativeView:(NvPlatformView *)view;
/// Marks a mounted native view as temporarily reparented into an external OS surface (such as a
/// native context-menu preview or accessory overlay) so scene sync preserves its external host and
/// host-owned frame until restored. Calls are refcounted per `nodeId`.
- (void)setNodeId:(uint32_t)nodeId externallyHosted:(BOOL)hosted;
/// Records a native user scroll offset already forwarded to Rust so subsequent scene syncs
/// only apply independent Rust-side changes (anchor compensation / layout clamps).
- (void)recordNativeScrollOffset:(CGPoint)offset forNodeId:(uint32_t)nodeId;
/// Delegates focus/blur/focused queries to the node's `NativeViewComponent` plugin (if any).
- (BOOL)focusNodeId:(uint32_t)nodeId;
/// Whether a plugin control stands for `nodeId`: it has a focus of its own and reports it.
- (BOOL)isPluginNodeId:(uint32_t)nodeId;
- (BOOL)blurNodeId:(uint32_t)nodeId;
- (uint32_t)focusedPluginNodeId;
- (void)clearNativeNodeViews;
/// Runs one bounded main-thread idle preallocation slice within `frameBudgetNs`, respecting
/// frame-slack and overrun cooldown from `[lastFrameStartNs, lastFrameEndNs]`.
- (uint32_t)preallocateIdleViewsWithBudgetNs:(uint64_t)frameBudgetNs
                            lastFrameStartNs:(uint64_t)lastFrameStartNs
                              lastFrameEndNs:(uint64_t)lastFrameEndNs
                               factoryFailed:(nullable BOOL *)outFactoryFailed;
/// Immediately drains every preallocated view not yet mounted.
- (NSUInteger)drainPreallocPool;
/// Resumes idle preallocation after a memory-pressure drain/pause.
- (void)resumePreallocAfterMemoryPressure;
/// Forwards OS memory pressure or backgrounding to all registered component plugins.
- (void)setReducedMotion:(BOOL)reduced;
- (void)notifyMemoryPressure:(NvMemoryPressureLevel)level;
/// Forces the next `syncFromScene:` to run a full pass (re-evaluating plugin tags without
/// re-dispatching already delivered frame commands).
- (void)forceResync;

#ifdef __cplusplus
/// Registers (or replaces by `table_key()`) an opt-in `ComponentPlugin` (`PaintComponent` or
/// `NativeViewComponent`) and marks the tree for resync.
- (void)registerTablePlugin:(std::shared_ptr<nv::apple::ComponentPlugin>)plugin;
/// Registers (or replaces by `descriptor.table_key`) a lazy component plugin factory that is only
/// materialized when a synced scene actually contains that table.
- (void)registerLazyTablePlugin:(nv::apple::LazyPluginDescriptor)descriptor;
/// The table key of every registered plugin (what this host realizes natively).
- (std::vector<uint64_t>)registeredTableKeys;
/// Number of registered vs materialized component plugins (diagnostics & tests).
@property (nonatomic, readonly) NSUInteger registeredPluginCount;
@property (nonatomic, readonly) NSUInteger materializedPluginCount;
/// Installs a zero-copy resource span provider borrowing directly from the active scene guard.
- (void)setResourceSpanProvider:(nv::apple::ResourceSpanProvider)provider;
/// Reconciles the published scene held by `guard`.
- (void)syncFromScene:(const nv::host::SceneReader &)scene;
/// Updates scroll-container viewport culling for `nodeId` at `offset` against the current scene.
- (void)updateScrollViewportForNodeId:(uint32_t)nodeId
                               offset:(CGPoint)offset
                                scene:(const nv::host::SceneReader &)scene;
/// The shared top-layer policy over the open overlays of the last sync.
- (nv::host::TopLayerPolicy)topLayer;
/// Refreshes open portals even when the overlay list did not change.
- (void)syncNativePopoverAppearance;
/// Installs host callbacks for native OS popover portals.
- (void)setNativePopoverCallbacks:(nv::apple::NativePopoverCallbacks)callbacks;
/// Installs host callbacks for iOS 18+ UIKit native zoom transitions.
- (void)setZoomTransitionCallbacks:(nv::apple::ZoomTransitionCallbacks)callbacks;
/// Installs host callbacks for iOS UIKit native docked-sheet transitions.
- (void)setDockedSheetCallbacks:(nv::apple::DockedSheetCallbacks)callbacks;
#if TARGET_OS_OSX
- (std::optional<nv::apple::NativePopoverHit>)findNativePopoverForWindow:(nullable NSWindow *)window;
- (BOOL)isNativePopoverWindow:(nullable NSWindow *)window;
- (BOOL)isViewInNativePopover:(nullable NSView *)view;
- (nullable NSView *)focusedViewInNativePopovers;
#endif
- (BOOL)shouldSuppressPopoverAnchorClickForNodeId:(uint32_t)nodeId;
#endif

@end

NS_ASSUME_NONNULL_END
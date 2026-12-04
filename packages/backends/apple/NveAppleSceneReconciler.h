#pragma once

#import "NveAppleTablePlugin.h"

#ifdef __cplusplus
#include <nve/host/top_layer_policy.hpp>
#endif

NS_ASSUME_NONNULL_BEGIN

@class NveAppleOverlayContainerView;

/// Thin UIKit / AppKit adapter consumed by `NveAppleSceneReconciler` and `NveAppleComponentHost`.
@protocol NveAppleComponentViewAdapter <NSObject>

/// Container every runtime root view mounts into.
- (NvePlatformView *)nveHostRootView;
- (void)nveEmitEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload;
/// Creates the platform view realizing `node.kind` (label, text field, scroll view, container).
- (NvePlatformView *)nveCreateNativeViewForNode:(const nve::apple::NodeView &)node;
/// Applies content, style, and semantics.
- (void)nveUpdateNativeView:(NvePlatformView *)view
                    forNode:(const nve::apple::NodeView &)node;

@optional
/// Invoked for every outbound app event with its raw `NveBinValue` (or event arena) payload bytes.
- (void)nveEmitEvent:(NSString *)eventName payloadBytes:(NSData *)payloadBytes;
/// Fast-path query: return `NO` when no dictionary event consumer is active so `drainEmittedEvents`
/// skips `NSDictionary` boxing. Default (when unimplemented): `YES`.
- (BOOL)nveWantsEventPayloadDictionary;
/// Fast-path query: return `NO` when no binary event consumer is active so `drainEmittedEvents`
/// skips copying `NSData`. Default (when unimplemented): `respondsToSelector:@selector(nveEmitEvent:payloadBytes:)`.
- (BOOL)nveWantsEventPayloadBytes;
/// Invoked on the main queue whenever `set_intrinsic_size_invalidated_callback` fires.
- (void)nveIntrinsicSizeDidInvalidate;
/// Invoked right before a managed native view is removed and released.
- (void)nveWillDestroyNativeView:(NvePlatformView *)view forNodeId:(uint32_t)nodeId;
/// Container override for mounting children (e.g. AppKit `NSScrollView.documentView`).
- (NvePlatformView *)nveChildContainerForParentView:(NvePlatformView *)parentView;
/// Content size of a scroll node after its children were laid out.
- (void)nveUpdateScrollView:(NvePlatformView *)scrollView contentSize:(CGSize)contentSize;
/// Runtime scroll offset (programmatic `requested_scroll_seq` when `explicitSeek` is YES, or
/// Layer-1 scroll anchoring when NO — hosts must not abort live user drag/rubber-band on NO).
- (void)nveUpdateScrollView:(NvePlatformView *)scrollView
              contentOffset:(CGPoint)contentOffset
               explicitSeek:(BOOL)explicitSeek;

@end

/// Apple adapter of host-cxx's `RetainedTree` over the zero-copy runtime scene: one retained
/// native view per live node, O(changed) per frame (removed, dirty, moved — geometry only — and the
/// clean views whose resource bytes were rewritten), inherited typography cascades, subviews in
/// paint order (scene order by `z_index`), scroll content sizes, and opt-in `PaintComponent` /
/// `NativeViewComponent` module views with exact-once command dispatch.
@interface NveAppleSceneReconciler : NSObject

/// Weak back-reference to the owning `NveAppleComponentHost` (handed to `NativeViewComponent` callbacks).
@property (nonatomic, weak, nullable) NveAppleComponentHost *componentHost;
/// Views (re)applied by the last sync (`update`s), geometry-only moves, and removals.
@property (nonatomic, readonly) uint32_t lastReconciledDirtyCount;
@property (nonatomic, readonly) uint32_t lastReconciledMovedCount;
@property (nonatomic, readonly) uint32_t lastReconciledRemovedCount;
@property (nonatomic, readonly) NSUInteger mountedViewCount;
@property (nonatomic, readonly, nullable) NvePlatformView *contentContainerView;
@property (nonatomic, readonly, nullable) NveAppleOverlayContainerView *overlayContainerView;

- (instancetype)initWithAdapter:(id<NveAppleComponentViewAdapter>)adapter
                      resources:(NveAppleResourceProvider)resources NS_DESIGNATED_INITIALIZER;
- (instancetype)init NS_UNAVAILABLE;

- (nullable NvePlatformView *)nativeViewForNodeId:(uint32_t)nodeId;
- (uint32_t)nodeIdForNativeView:(NvePlatformView *)view;
/// Delegates focus/blur/focused queries to the node's `NativeViewComponent` plugin (if any).
- (BOOL)focusNodeId:(uint32_t)nodeId;
- (BOOL)blurNodeId:(uint32_t)nodeId;
- (uint32_t)focusedPluginNodeId;
- (void)clearNativeNodeViews;
/// Forwards OS memory pressure or backgrounding to all registered component plugins.
- (void)notifyMemoryPressure:(NveMemoryPressureLevel)level;
/// Forces the next `syncFromScene:` to run a full pass (re-evaluating plugin tags without
/// re-dispatching already delivered frame commands).
- (void)forceResync;

#ifdef __cplusplus
/// Registers (or replaces by `table_key()`) an opt-in `ComponentPlugin` (`PaintComponent` or
/// `NativeViewComponent`) and marks the tree for resync.
- (void)registerTablePlugin:(std::shared_ptr<nve::apple::ComponentPlugin>)plugin;
/// Reconciles the published scene held by `guard`.
- (void)syncFromScene:(const nve::host::SceneReader &)scene;
/// The shared top-layer policy over the open overlays of the last sync.
- (nve::host::TopLayerPolicy)topLayer;
#endif

@end

NS_ASSUME_NONNULL_END
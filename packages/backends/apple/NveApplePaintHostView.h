#pragma once

#import "NveAppleComponentViewBase.h"
#import "NveAppleTablePlugin.h"

#include <cstddef>
#include <cstdint>
#include <memory>

NS_ASSUME_NONNULL_BEGIN

/// Shared container-capable paint view for all Apple `PaintComponent` modules (`nve.svg`,
/// `nve.canvas`, and future vector/data-viz components).
///
/// Subclasses `NveAppleContainerView` so overflow-aware child hit-testing is inherited directly,
/// while gating self-hits on macOS with `takes_node_presses(self)`. `drawRect:` paints
/// `PaintPhase::BeforeBorders` behind `CALayer.borderWidth` and subviews; a transparent overlay
/// subview above children is attached lazily ONLY when a component requests `PaintPhase::Foreground`.
@interface NveApplePaintHostView : NveAppleContainerView

/// Packed `NodeId` painted by this host view.
@property (nonatomic, readonly) uint32_t nvePaintNodeId;
/// Number of counted redraws scheduled via `nveScheduleRedraw` (or backing-scale changes).
@property (nonatomic, readonly) uint64_t redrawCount;
/// Whether the attached `PaintComponent` currently holds a non-empty paint payload for this node.
@property (nonatomic, readonly) BOOL hasPaintPayload;
/// Byte length of the attached `PaintComponent` payload for this node (`0` when absent).
@property (nonatomic, readonly) size_t paintPayloadLength;
/// Whether a lazy foreground overlay subview is currently attached above child views.
@property (nonatomic, readonly) BOOL hasForegroundOverlay;

/// Schedules one counted redraw on this view (and its foreground overlay if attached).
- (void)nveScheduleRedraw;
/// Keeps any lazy `PaintPhase::Foreground` overlay above all child views after z-order restacking.
- (void)nvePromoteForegroundOverlay;

#ifdef __cplusplus
/// Binds this host view to `component` for packed `nodeId` (passing `nullptr` detaches it).
- (void)setPaintComponent:(std::shared_ptr<nve::apple::PaintComponent>)component
                forNodeId:(uint32_t)nodeId;
#endif

@end

NS_ASSUME_NONNULL_END

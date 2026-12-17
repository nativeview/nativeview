// Module-private interface of `NvAppleImageView` shared by `Plugin.mm` and `View.mm`.
#pragma once

#import <nv/image/apple/plugin.h>
#import <nv/apple/component_host.h>
#import <nv/apple/node_press.h>

#include <nv/media_fit/placement.hpp>

NS_ASSUME_NONNULL_BEGIN

@interface NvAppleImageView ()
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvHost;
@property (nonatomic, assign) uint32_t nvNodeId;
/// Fit, position and view box (`nv::media_fit::compute_placement`).
@property (nonatomic, assign) nv::media_fit::Framing nvFraming;
@property (nonatomic, assign) uint32_t nvSampling;
@property (nonatomic, assign) float nvBorderRadius;
@property (nonatomic, copy, nullable) void (^nvOnGeometryChange)(NvAppleImageView *view);
- (void)_nvHandleImagePress:(NvAppleNodePressRecognizer *)recognizer;
@end

NS_ASSUME_NONNULL_END

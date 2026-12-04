#pragma once

#import <AppKit/AppKit.h>
#import "NveAppleComponentViewBase.h"

NS_ASSUME_NONNULL_BEGIN

/// Reusable AppKit surface view realizing an `NveSceneView` as native `NSView` / `NveLabelTextField` /
/// `NSScrollView` / CoreGraphics views with external OS drag-and-drop (`<NSDraggingDestination>`).
///
/// Module-free backend layer: contains zero OS Direct-FFI or `app_scene` module dependencies.
/// Thin shells such as `RCTNveMacComponentView` (in `hosts/macos-shell`) subclass this to add
/// React Native macOS Fabric delegate forwarding.
@interface NveAppKitSurfaceView : NveAppleComponentViewBase
@end

/// External OS drag-and-drop entry points (`<NSDraggingDestination>` delegates here; also testable headlessly).
@interface NveAppKitSurfaceView (DragDrop) <NSDraggingDestination>
- (NSDragOperation)handleExternalDragUpdatedAtPoint:(NSPoint)point
                                          filePaths:(nullable NSArray<NSString *> *)filePaths
                                               text:(nullable NSString *)text;
- (void)handleExternalDragExited;
- (BOOL)handleExternalDropAtPoint:(NSPoint)point
                        filePaths:(nullable NSArray<NSString *> *)filePaths
                             text:(nullable NSString *)text;
@end

NS_ASSUME_NONNULL_END

#pragma once

#import <AppKit/AppKit.h>
#import <nv/apple/component_view_base.h>

NS_ASSUME_NONNULL_BEGIN

/// Reusable AppKit surface view realizing an `NvSceneView` as native `NSView` / `NvLabelTextField` /
/// `NSScrollView` / CoreGraphics views with external OS drag-and-drop (`<NSDraggingDestination>`).
///
/// Module-free backend layer: contains zero OS Direct-FFI or `app_scene` module dependencies.
/// Thin shells such as `RCTNvMacComponentView` (in `hosts/macos-shell`) subclass this to add
/// React Native macOS Fabric delegate forwarding.
@interface NvAppKitSurfaceView : NvAppleComponentViewBase
@end

/// External OS drag-and-drop entry points (`<NSDraggingDestination>` delegates here; also testable headlessly).
@interface NvAppKitSurfaceView (DragDrop) <NSDraggingDestination>
- (NSDragOperation)handleExternalDragUpdatedAtPoint:(NSPoint)point
                                          filePaths:(nullable NSArray<NSString *> *)filePaths
                                               text:(nullable NSString *)text;
- (void)handleExternalDragExited;
- (BOOL)handleExternalDropAtPoint:(NSPoint)point
                        filePaths:(nullable NSArray<NSString *> *)filePaths
                             text:(nullable NSString *)text;
@end

NS_ASSUME_NONNULL_END

#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/context_menu/nv_context_menu_tables.generated.h>

#include <memory>

#ifdef __cplusplus
namespace nv::context_menu::apple {

/// Returns an opt-in `NativeViewComponent` realizing `nv.context_menu` (`NV_TABLE_CONTEXT_MENU_DESC`):
/// - On iOS / iPadOS / visionOS: attaches a real `UIContextMenuInteraction` +
///   `UIContextMenuInteractionDelegate` (`UIAction`, `UIMenu`, `UIMenuElementAttributes`,
///   `UIMenuElementState`, `UIMenuOptionsDisplayInline` / `Destructive` / `SingleSelection`,
///   `UIDeferredMenuElement`, custom preview `UIViewController` + `UIContextMenuInteractionCommitStyle`,
///   and interactive `MenuAccessory` overlays) to a child-hosting container view.
/// - On tvOS: attaches a `UILongPressGestureRecognizer` (Siri Remote Select long-press)
///   presenting a `UIAlertController` (`UIAlertControllerStyleActionSheet`) with destructive,
///   disabled, checkmark/mixed, inline and drill-down nested submenus, and live deferred resolution.
/// - On macOS: mounts a child-hosting `NvAppleContainerView` subclass serving a real AppKit
///   `NSMenu` / `NSMenuItem` on right-click (`menuForEvent:`) with submenus, inline sections,
///   tri-state checkmarks (`NSControlStateValueMixed`/`On`/`Off`), subtitles, SF Symbol icons,
///   destructive red styling, and live deferred item updates.
std::shared_ptr<nv::apple::NativeViewComponent> make_context_menu_view_component();

}  // namespace nv::context_menu::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::context_menu::apple::make_context_menu_view_component, NV_TABLE_CONTEXT_MENU_KEY, nullptr)
#endif

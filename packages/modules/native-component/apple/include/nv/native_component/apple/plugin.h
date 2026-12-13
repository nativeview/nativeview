// `nv.native_component` on Apple hosts (AppKit + UIKit): the app-facing ObjC factory registry and
// the opt-in `NativeViewComponent` the host catalog registers.
//
// An app registers an `NvNativeComponentFactory` per component name (the RN
// `codegenNativeComponent` name) through `NvNativeComponentRegistry`, before or after the host
// starts. Factories are stored in the shared C++ `nv::native_component::registry<NvPlatformView *>()`,
// so the semantics match the GTK / Qt / Windows hosts (`nv/native_component/core.hpp`).
#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/native_component/nv_native_component_tables.generated.h>

#ifdef __cplusplus
#include <memory>
#endif

NS_ASSUME_NONNULL_BEGIN

/// Reports a component event to the runtime: custom event `name` (the RN event prop, e.g.
/// `onChange`) with optional `NvBinValue` payload bytes. Thread-safe (hops to the main queue);
/// `NO` when the host is gone or the event is invalid.
typedef BOOL (^NvNativeComponentEmit)(NSString *name, NSData *_Nullable payload);

/// Creates and updates the native views of one component name. Called on the main thread.
@protocol NvNativeComponentFactory <NSObject>
/// Creates the view for `props` (verbatim `NvBinValue` map bytes); `emit` stays valid until
/// `releaseView:`.
- (NvPlatformView *)createViewWithProps:(NSData *)props emit:(NvNativeComponentEmit)emit;
/// Re-feeds `view` after its props bytes changed.
- (void)updateView:(NvPlatformView *)view props:(NSData *)props;
@optional
/// Drops per-view state before the host detaches and frees `view` (the host owns the view).
- (void)releaseView:(NvPlatformView *)view;
/// Where the node's NV children mount (default: the view itself).
- (nullable NvPlatformView *)childContainerForView:(NvPlatformView *)view;
@end

/// Thread-safe process-wide name → factory map.
@interface NvNativeComponentRegistry : NSObject
/// Registers (or replaces) the factory of `name`; nodes mounted afterwards use it.
+ (void)registerFactory:(id<NvNativeComponentFactory>)factory forName:(NSString *)name;
- (instancetype)init NS_UNAVAILABLE;
@end

/// The visible view of a component no factory is registered for (or whose name is oversized).
@interface NvNativeComponentPlaceholderView : NvPlatformView
/// `nv::native_component::placeholder_label(name)`.
@property (nonatomic, copy, readonly) NSString *label;
@end

NS_ASSUME_NONNULL_END

#ifdef __cplusplus
namespace nv::native_component::apple {

/// The opt-in `NativeViewComponent` realizing `nv.native_component` through the registry.
std::shared_ptr<nv::apple::NativeViewComponent> make_native_component_view_component();

}  // namespace nv::native_component::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::native_component::apple::make_native_component_view_component, NV_TABLE_NATIVE_COMPONENT_KEY, nullptr)
#endif

#pragma once

#import <TargetConditionals.h>
#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#else
#import <UIKit/UIKit.h>
#endif

NS_ASSUME_NONNULL_BEGIN

/// The recognizer NV installs on the view of a node that takes presses. AppKit and UIKit attach
/// recognizers of their own to controls and text views (e.g. AppKit's `NSControlGestureRecognizer`
/// on a label once its window handles a click), so this class, never a recognizer count, marks a
/// pressable view.
#if TARGET_OS_OSX
@interface NvAppleNodePressRecognizer : NSClickGestureRecognizer
#else
@interface NvAppleNodePressRecognizer : UITapGestureRecognizer
#endif
@end

NS_ASSUME_NONNULL_END

#ifdef __cplusplus
namespace nv::apple {
/// Whether `view` takes NV node presses itself (a passive label, image or canvas passes hits on to its ancestors).
template <class View> [[nodiscard]] inline bool takes_node_presses(View *_Nonnull view) {
  for (id r in view.gestureRecognizers) if ([r isKindOfClass:[NvAppleNodePressRecognizer class]]) return true;
  return false;
}
template <class View> inline void remove_node_press_recognizers(View *_Nullable view) {
  for (id g in [view.gestureRecognizers copy]) if ([g isKindOfClass:[NvAppleNodePressRecognizer class]]) [view removeGestureRecognizer:g];
}
template <class View> inline void sync_node_press_recognizer(View *_Nonnull view, id _Nonnull target, SEL _Nonnull action, bool on) {
  if (on && !takes_node_presses(view)) [view addGestureRecognizer:[[NvAppleNodePressRecognizer alloc] initWithTarget:target action:action]];
  else if (!on && takes_node_presses(view)) remove_node_press_recognizers(view);
}
}  // namespace nv::apple
#endif

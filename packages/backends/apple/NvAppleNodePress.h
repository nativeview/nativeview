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

/// Whether `view` takes NV node presses itself (a passive label, image or canvas passes hits on
/// to its ancestors instead).
template <class View>
[[nodiscard]] inline bool takes_node_presses(View *_Nonnull view) {
  for (id recognizer in view.gestureRecognizers) {
    if ([recognizer isKindOfClass:[NvAppleNodePressRecognizer class]]) return true;
  }
  return false;
}

}  // namespace nv::apple
#endif

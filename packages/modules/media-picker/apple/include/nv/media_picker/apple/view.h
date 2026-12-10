/* Apple `nv.media_picker` presentation table plugin (iOS 17+ inline PHPickerViewController). */

#ifndef NV_MEDIA_PICKER_APPLE_VIEW_H
#define NV_MEDIA_PICKER_APPLE_VIEW_H

#import <TargetConditionals.h>

#if TARGET_OS_IOS
#import <UIKit/UIKit.h>

@interface NvAppleMediaPickerContainer : UIView
- (void)applyPickerId:(uint32_t)pickerId
       borderRadiusDp:(float)borderRadiusDp
          interactive:(BOOL)interactive;
- (void)detachPicker;
@end
#endif

#endif /* NV_MEDIA_PICKER_APPLE_VIEW_H */

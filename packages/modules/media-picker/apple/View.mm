#import <nv/media_picker/apple/view.h>

#include "nv/media_picker/apple/impl.h"

#if TARGET_OS_IOS

@implementation NvAppleMediaPickerContainer {
  uint32_t _nvPickerId;
  float _nvBorderRadiusDp;
  BOOL _nvInteractive;
}

- (instancetype)initWithFrame:(CGRect)frame {
  self = [super initWithFrame:frame];
  if (self) {
    _nvPickerId = 0u;
    _nvBorderRadiusDp = 0.0f;
    _nvInteractive = YES;
  }
  return self;
}

- (void)dealloc {
  [self detachPicker];
}

- (void)applyPickerId:(uint32_t)pickerId
       borderRadiusDp:(float)borderRadiusDp
          interactive:(BOOL)interactive {
  if (_nvPickerId != 0u && _nvPickerId != pickerId) {
    nv_media_picker_apple_detach_view(_nvPickerId, (uintptr_t)(__bridge void*)self);
  }
  _nvPickerId = pickerId;
  _nvBorderRadiusDp = borderRadiusDp;
  _nvInteractive = interactive;
  if (pickerId == 0u) {
    self.layer.cornerRadius = (CGFloat)(borderRadiusDp > 0.0f ? borderRadiusDp : 0.0f);
    self.clipsToBounds = YES;
    self.userInteractionEnabled = interactive;
    return;
  }
  (void)nv_media_picker_apple_attach_view(
      pickerId, (__bridge void*)self, borderRadiusDp, interactive ? true : false);
}

- (void)detachPicker {
  if (_nvPickerId != 0u) {
    nv_media_picker_apple_detach_view(_nvPickerId, (uintptr_t)(__bridge void*)self);
    _nvPickerId = 0u;
  }
}

@end

#endif

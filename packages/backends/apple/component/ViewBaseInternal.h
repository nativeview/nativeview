#pragma once

#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>

NS_ASSUME_NONNULL_BEGIN

@interface NvAppleComponentViewBase () {
 @package
  NvAppleComponentHost *_nvHost;
#if TARGET_OS_OSX
  __weak NSEvent *_Nullable _nvLastKeyDownEvent;
  NSTimeInterval _nvLastKeyDownTimestamp;
  unsigned short _nvLastKeyDownKeyCode;
  BOOL _nvHasLastKeyDown;
  BOOL _nvLastKeyDownConsumed;
#endif
}
@end

NS_ASSUME_NONNULL_END

#pragma once

#import "State.h"

#if TARGET_OS_OSX
#import <nv/text_input/apple/mac_input_field.h>
@interface NvAppleTextInputDelegate : NSObject <NvInputFieldDelegate, NSTextStorageDelegate>
#else
#import "IosInputField.h"
@interface NvAppleTextInputDelegate : NSObject <UITextFieldDelegate, UITextViewDelegate>
#endif
- (instancetype)initWithState:(std::weak_ptr<nv::text_input::apple::TextInputPluginState>)state
                       nodeId:(uint32_t)nodeId;
- (void)invalidate;
#if !TARGET_OS_OSX
- (void)handleTextFieldChanged:(UITextField *)field;
#endif
@end

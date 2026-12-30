#pragma once

#import "State.h"

#if TARGET_OS_OSX
#import <nv/text_input/apple/mac_input_field.h>
#else
#import "IosInputField.h"
#endif

#if TARGET_OS_OSX
@interface NvAppleTextInputDelegate : NSObject <NvInputFieldDelegate>
#else
@interface NvAppleTextInputDelegate : NSObject <UITextFieldDelegate, UITextViewDelegate>
#endif
- (instancetype)initWithState:(std::weak_ptr<nv::text_input::apple::TextInputPluginState>)state
                       nodeId:(uint32_t)nodeId;
- (void)invalidate;
#if TARGET_OS_OSX
/// Starts tracking `field`'s field editor once it is attached and not yet observed.
- (void)nvInputFieldDidAttachEditor:(NSTextField *)field;
- (void)nvInputFieldDidDetachEditor:(NSTextField *)field;
#else
- (void)handleTextFieldChanged:(UITextField *)field;
#endif
@end

#pragma once

#import <TargetConditionals.h>

#if !TARGET_OS_OSX

#import <UIKit/UIKit.h>

NS_ASSUME_NONNULL_BEGIN

/// Keeps the keyboard on the screen from when a press ends an edit until the app has answered it. UIKit takes the keyboard away
/// as soon as no text input has the focus, even if the app opens the next field in the same turn: it would go down and come up.
/// People and VoiceOver do not notice this view, and the app never hears of it.
@interface NvAppleKeyboardHolder : UIView <UIKeyInput>
/// Whether the keyboard is on the screen because of this view.
@property (nonatomic, readonly) BOOL isHolding;
/// What gets the focus of the OS in `letGo` (`nil`: nothing).
@property (nonatomic, weak, nullable) UIView *successor;
/// Takes the keyboard from `field`, which ends its edit as usual. Does nothing if `field` is not being edited.
- (void)takeKeyboardFrom:(nullable UIView *)field;
/// Gives the focus to `successor`, unless a field has it by now. Then this view is gone.
- (void)letGo;
@end

NS_ASSUME_NONNULL_END

#endif

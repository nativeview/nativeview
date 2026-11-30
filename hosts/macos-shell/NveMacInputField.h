#pragma once

#import "NveAppleSupport.h"

NS_ASSUME_NONNULL_BEGIN

/// `NodeKind::TextInput` field: an unbezeled `NSTextField` (the node's CSS border, background and
/// radius are its layer's) whose `NveInputCell` draws and edits its text inside the node's CSS
/// content box (border + padding, `NveContentBoxView`), a single line vertically centered there as
/// a web `<input>` centers it.
@interface NveInputTextField : NSTextField <NveContentBoxView>
/// The content box the text lays out in, relative to the bounds (empty: the whole bounds).
@property (nonatomic, readonly) CGRect nveContentBox;
@end

/// The secure-entry variant (`NSSecureTextField` keeps its bullet echo and secure input mode).
@interface NveSecureInputTextField : NSSecureTextField <NveContentBoxView>
@property (nonatomic, readonly) CGRect nveContentBox;
@end

namespace nve::apple {

/// A new `NveInputTextField` or, for secure entry, `NveSecureInputTextField`.
NSTextField *make_input_field(bool secure);

}  // namespace nve::apple

NS_ASSUME_NONNULL_END

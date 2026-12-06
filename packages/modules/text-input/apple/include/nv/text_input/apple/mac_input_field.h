#pragma once

#import <nv/apple/support.h>

#if TARGET_OS_OSX

NS_ASSUME_NONNULL_BEGIN

/// `nv.text_input` AppKit field: an unbezeled `NSTextField` (the node's CSS border, background and
/// radius are its layer's) whose `NvInputCell` draws and edits its text inside the node's CSS
/// content box (border + padding, `NvContentBoxView`), a single line vertically centered there as
/// a web `<input>` centers it.
@interface NvInputTextField : NSTextField <NvContentBoxView>
/// The content box the text lays out in, relative to the bounds (empty: the whole bounds).
@property (nonatomic, readonly) CGRect nvContentBox;
@end

/// The secure-entry variant (`NSSecureTextField` keeps its bullet echo and secure input mode).
@interface NvSecureInputTextField : NSSecureTextField <NvContentBoxView>
@property (nonatomic, readonly) CGRect nvContentBox;
@end

namespace nv::text_input::apple {

/// A new `NvInputTextField` or, for secure entry, `NvSecureInputTextField`.
NSTextField *make_input_field(bool secure);

}  // namespace nv::text_input::apple

NS_ASSUME_NONNULL_END

#endif

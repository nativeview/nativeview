#pragma once

#import <nv/apple/support.h>

#if TARGET_OS_OSX

NS_ASSUME_NONNULL_BEGIN

/// Focus hooks of `NvInputTextField` / `NvSecureInputTextField`. AppKit sends
/// `controlTextDidBeginEditing:` only on the first text mutation (never on click, Tab,
/// `makeFirstResponder:` or a read-only field) and `controlTextDidEndEditing:` before the cell
/// takes its value back from the field editor, so the field reports both edges itself.
@protocol NvInputFieldDelegate <NSTextFieldDelegate>
/// The field became first responder and `field.currentEditor` is its attached field editor.
- (void)nvInputFieldDidAttachEditor:(NSTextField *)field;
/// Editing ended and the field editor detached: the cell draws its own attributed value again.
- (void)nvInputFieldDidDetachEditor:(NSTextField *)field;
@end

/// `nv.text_input` AppKit field: an unbezeled `NSTextField` (the node's CSS border, background and
/// radius are its layer's) whose `NvInputCell` draws and edits its text inside the node's CSS
/// content box (border + padding, `NvContentBoxView`), a single line vertically centered there as
/// a web `<input>` centers it. Like a web `readonly` input, a selectable read-only field accepts
/// first responder (click, Tab, `makeFirstResponder:`) so its text can be selected.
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

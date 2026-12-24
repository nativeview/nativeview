//! Menu icon lookup shared by the leaves that draw icons themselves (Web, Skia).
//!
//! Platforms with a system symbol font (`SF Symbols`) resolve [`crate::MenuAction::icon`] names
//! natively. Everywhere else [`menu_icon`] maps the common SF Symbol names to bundled Lucide
//! pictures and resolves `"<pack>:<name>"` identifiers through [`IconRegistry::global`]. A name it
//! does not know yields `None`: the row is drawn without an icon, never with a placeholder glyph.

use nativeview_icons::IconRegistry;
use nativeview_svg::SvgPicture;
use nativeview_svg_macros::svg_picture;

/// Check mark of a selected (`MenuItemState::On`) row.
pub static CHECK: SvgPicture = svg_picture!("assets/icons/check.svg");
/// Dash of a partially selected (`MenuItemState::Mixed`) row.
pub static MIXED: SvgPicture = svg_picture!("assets/icons/minus.svg");
/// Trailing chevron of a submenu row. Mirrored in right-to-left layouts.
pub static CHEVRON_FORWARD: SvgPicture = svg_picture!("assets/icons/chevron-right.svg");
/// Leading chevron of the row that returns to the parent menu. Mirrored in right-to-left layouts.
pub static CHEVRON_BACK: SvgPicture = svg_picture!("assets/icons/chevron-left.svg");

macro_rules! symbols {
    ($name:expr; $($($sf:literal)|+ => $file:tt,)+) => {
        match $name {
            $($($sf)|+ => {
                static PICTURE: SvgPicture = svg_picture!($file);
                Some(PICTURE.clone())
            })+
            _ => None,
        }
    };
}

/// Resolves an icon name (SF Symbol name, with or without its `.fill` variant, or a registered
/// `"<pack>:<name>"` identifier) to a picture.
#[must_use]
pub fn menu_icon(name: &str) -> Option<SvgPicture> {
    if name.contains(':') {
        return IconRegistry::global().resolve(name).map(|icon| icon.picture);
    }
    symbols!(name.strip_suffix(".fill").unwrap_or(name);
        "archivebox" => "assets/icons/archive.svg",
        "arrow.down.circle" | "square.and.arrow.down" => "assets/icons/download.svg",
        "arrow.up.right.square" => "assets/icons/external-link.svg",
        "arrowshape.turn.up.left" => "assets/icons/reply.svg",
        "arrowshape.turn.up.right" => "assets/icons/forward.svg",
        "bell" => "assets/icons/bell.svg",
        "bell.slash" => "assets/icons/bell-off.svg",
        "bookmark" => "assets/icons/bookmark.svg",
        "calendar" => "assets/icons/calendar.svg",
        "checkmark" => "assets/icons/check.svg",
        "checkmark.square" => "assets/icons/square-check.svg",
        "clock" => "assets/icons/clock.svg",
        "doc" | "doc.text" => "assets/icons/file-text.svg",
        "doc.on.doc" => "assets/icons/copy.svg",
        "envelope" | "envelope.badge" => "assets/icons/mail.svg",
        "envelope.open" => "assets/icons/mail-open.svg",
        "eye" => "assets/icons/eye.svg",
        "eye.slash" => "assets/icons/eye-off.svg",
        "flag" => "assets/icons/flag.svg",
        "folder" => "assets/icons/folder.svg",
        "gearshape" => "assets/icons/settings.svg",
        "heart" => "assets/icons/heart.svg",
        "info.circle" => "assets/icons/info.svg",
        "link" => "assets/icons/link.svg",
        "list.bullet" => "assets/icons/list.svg",
        "lock" => "assets/icons/lock.svg",
        "magnifyingglass" => "assets/icons/search.svg",
        "minus" => "assets/icons/minus.svg",
        "pencil" => "assets/icons/pencil.svg",
        "person" => "assets/icons/user.svg",
        "person.2" => "assets/icons/users.svg",
        "photo" => "assets/icons/image.svg",
        "pin" => "assets/icons/pin.svg",
        "plus" => "assets/icons/plus.svg",
        "square.and.arrow.up" => "assets/icons/share.svg",
        "star" => "assets/icons/star.svg",
        "tag" => "assets/icons/tag.svg",
        "trash" => "assets/icons/trash-2.svg",
        "xmark.circle" => "assets/icons/circle-x.svg",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_variants_share_the_outline_picture_and_unknown_names_have_none() {
        let pin = menu_icon("pin").expect("bundled icon");
        assert_eq!(menu_icon("pin.fill").expect("bundled icon"), pin);
        assert!(menu_icon("not.a.symbol").is_none());
        assert!(menu_icon("nopack:nothing").is_none());
    }
}

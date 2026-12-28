//! Platform-idiomatic [`ShortcutHint`] badge component and platform-style detection tests.

use nativeview_shortcuts::ShortcutSpec;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::TextAlign;
use nativeview_view::{OptProp, OptTextProp, Prop, Text, View, component};

use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

use super::use_platform_key_style;

/// Compact platform-idiomatic keyboard shortcut badge (e.g. `⌘K` on Apple, `Ctrl+K` elsewhere).
#[component]
pub fn ShortcutHint(
    spec: Prop<ShortcutSpec>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    let platform = use_platform_key_style();
    let spec = spec.into_copy();

    Text(move || {
        let mut label = String::with_capacity(16);
        spec.with(|s| s.format_into(platform, &mut label));
        label
    })
    .test_id(test_id)
    .style(move || {
        let theme = use_theme();
        TypedStyle::new()
            .padding_xy(theme.spacing.xs, 2.0)
            .surface(TypedSurfaceStyle {
                background: theme.surface.subtle,
                border_width: 1.0,
                border_color: theme.border.default,
                border_radius: theme.radius.sm,
                opacity: 1.0,
                box_shadow: None,
            })
            .text_style(TypedTextStyle {
                color: theme.text.secondary,
                font_size: theme.typography.caption.size,
                font_weight: 600,
                text_align: TextAlign::Center,
                opacity: 1.0,
            })
            .merge_opt(nv_style.get().as_ref())
    })
}

#[cfg(test)]
mod runtime_platform_shortcut_tests {
    use super::super::{PlatformKeyStyle, detect_platform_key_style};
    use nativeview_interop::traits::{PlatformOs, scoped_runtime_platform_os};

    #[test]
    fn detect_platform_key_style_follows_runtime_platform_os() {
        {
            let _guard = scoped_runtime_platform_os(PlatformOs::MacOs);
            assert_eq!(detect_platform_key_style(), PlatformKeyStyle::Apple);
        }
        {
            let _guard = scoped_runtime_platform_os(PlatformOs::Ios);
            assert_eq!(detect_platform_key_style(), PlatformKeyStyle::Apple);
        }
        {
            let _guard = scoped_runtime_platform_os(PlatformOs::Windows);
            assert_eq!(detect_platform_key_style(), PlatformKeyStyle::Standard);
        }
        {
            let _guard = scoped_runtime_platform_os(PlatformOs::Linux);
            assert_eq!(detect_platform_key_style(), PlatformKeyStyle::Standard);
        }
    }
}

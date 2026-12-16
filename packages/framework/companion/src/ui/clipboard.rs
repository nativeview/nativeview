use nativeview_app::use_direct_host;
use nativeview_clipboard::{ClipboardBackend, DirectClipboardClient};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, OverflowWrap};
use nativeview_ui::use_theme;
use nativeview_view::{AriaProps, Text, View};

pub(super) fn use_copy_text() -> impl Fn(&str) -> bool {
    let host = use_direct_host();
    move |text| {
        host.client::<DirectClipboardClient>()
            .is_some_and(|clipboard| clipboard.write_text(text).is_ok())
    }
}

pub(super) fn clipboard_status(
    message: LocalSignal<&'static str>,
    test_id: &'static str,
) -> impl View {
    Text(move || message.get())
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Status)
                .live(AriaLive::Polite),
        )
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.ui.size)
                .line_height_ratio(theme.typography.ui.line_height)
                .color(theme.text.secondary)
                .overflow_wrap(OverflowWrap::Anywhere)
        })
}

//! `module-fonts`: dynamically register and unregister a bundled WOFF2 font via
//! `DirectFontsClient`, and compute minimal Unicode ranges for text with `unicode_range_for_text`.

use nativeview_docs::{DemoPanel, try_use_docs_state};

use crate::playgrounds::source::region;

const MONO_FONT_ASSET: &str = "assets/fonts/jetbrains-mono-latin.woff2";

// region: demo
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nativeview_abi::{FlexAlign, FlexJustify, NvModStatus};
use nativeview_app::try_use_direct_host;
use nativeview_fonts::{
    DirectFontsClient, FontsAsyncBackend, RegisteredFont, unicode_range_for_text,
};
use nativeview_reactive::{
    LocalSignal, SharedSignal, create_effect, on_cleanup, use_shared_signal,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, FlexWrap, WhiteSpace};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, view};

const DEMO_FAMILY: &str = "NV Demo Mono";
const SPECIMEN: &str = "0123456789 · Harbor";

fn describe_font_error(status: NvModStatus) -> &'static str {
    match status {
        NvModStatus::Unsupported => "font loading is unsupported here",
        NvModStatus::InvalidArg => "invalid font family or URL",
        NvModStatus::Codec => "font file could not be loaded",
        NvModStatus::Cancelled => "cancelled",
        _ => "font host error",
    }
}

#[component]
pub fn RuntimeFontLoader(font_url: String) -> impl View {
    let handle = LocalSignal::new(None::<u32>);
    let busy = LocalSignal::new(false);
    let active_gen = Arc::new(AtomicU32::new(0));
    let pending_req = LocalSignal::new(None::<u64>);
    let status = LocalSignal::new("Font not registered yet.".to_owned());
    let reply = SharedSignal::new(None::<(u32, Result<RegisteredFont, NvModStatus>)>);
    let replied = use_shared_signal(&reply);
    let range = unicode_range_for_text(SPECIMEN);

    let gen_effect = Arc::clone(&active_gen);
    create_effect(move || {
        let Some((reply_gen, res)) = replied.get() else {
            return;
        };
        if reply_gen != gen_effect.load(Ordering::Acquire) {
            if let Ok(reg) = res
                && let Some(host) = try_use_direct_host()
                && let Some(client) = host.client::<DirectFontsClient>()
            {
                let _ = client.unregister(reg.handle);
            }
            return;
        }
        pending_req.set(None);
        busy.set(false);
        match res {
            Ok(reg) => {
                handle.set(Some(reg.handle));
                status.set(format!(
                    "Registered {} (handle #{}, weight {})",
                    reg.family, reg.handle, reg.weight
                ));
            }
            Err(err) => status.set(format!("Registration failed: {}.", describe_font_error(err))),
        }
    });

    let gen_cleanup = Arc::clone(&active_gen);
    let reply_cleanup = reply.clone();
    on_cleanup(move || {
        let prev_gen = gen_cleanup.fetch_add(1, Ordering::AcqRel);
        if let Some(host) = try_use_direct_host()
            && let Some(client) = host.client::<DirectFontsClient>()
        {
            if let Some(req_id) = pending_req.peek() {
                FontsAsyncBackend::cancel(&*client, req_id);
                pending_req.set(None);
            }
            if let Some(id) = handle.peek() {
                let _ = client.unregister(id);
            } else if let Some((rgen, Ok(reg))) = &*reply_cleanup.read()
                && *rgen == prev_gen
            {
                let _ = client.unregister(reg.handle);
            }
        }
    });

    let reply_send = reply.clone();
    let gen_send = Arc::clone(&active_gen);
    let toggle_font = move |()| {
        if busy.peek() {
            return;
        }
        let Some(host) = try_use_direct_host() else {
            status.set("Fonts host is unavailable here.".to_owned());
            return;
        };
        let Some(client) = host.client::<DirectFontsClient>() else {
            status.set("Fonts host is unavailable here.".to_owned());
            return;
        };
        if let Some(id) = handle.peek() {
            gen_send.fetch_add(1, Ordering::AcqRel);
            match client.unregister(id) {
                Ok(()) => {
                    handle.set(None);
                    status.set("Unregistered font face.".to_owned());
                }
                Err(err) => status.set(format!("Unregister failed: {}.", describe_font_error(err))),
            }
            return;
        }
        let next_gen = gen_send.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        busy.set(true);
        status.set("Loading font face…".to_owned());
        let sink = reply_send.clone();
        let gen_cb = Arc::clone(&gen_send);
        let req_id = client.register_file(
            DEMO_FAMILY,
            &font_url,
            Box::new(move |res: Result<RegisteredFont, NvModStatus>| {
                if gen_cb.load(Ordering::Acquire) != next_gen {
                    if let Ok(reg) = res
                        && let Some(host) = try_use_direct_host()
                        && let Some(client) = host.client::<DirectFontsClient>()
                    {
                        let _ = client.unregister(reg.handle);
                    }
                    return;
                }
                sink.update_if(|slot| {
                    if slot.as_ref().is_none_or(|prev| prev.0 <= next_gen) {
                        *slot = Some((next_gen, res));
                        true
                    } else {
                        false
                    }
                });
            }),
        );
        if gen_send.load(Ordering::Acquire) == next_gen && busy.peek() {
            pending_req.set(req_id);
        }
    };

    view! {
        Node(style: TypedStyle::col().width_px(330.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                test_id: "fonts-specimen",
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .gap(6.0)
                        .padding(14.0)
                        .radius(12.0)
                        .background(t.surface.subtle)
                        .border(1.0, t.border.default)
                },
            ) {
                Text(
                    SPECIMEN,
                    test_id: "fonts-specimen-text",
                    style: move || {
                        let base = TypedStyle::new()
                            .font_size(15.0)
                            .font_weight(500)
                            .color(use_theme().text.primary);
                        if handle.get().is_some() {
                            base.font_family(DEMO_FAMILY)
                        } else {
                            base
                        }
                    },
                )
                Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                    Text(
                        "Format: WOFF2",
                        style: move || {
                            TypedStyle::new()
                                .flex_shrink(0.0)
                                .white_space(WhiteSpace::NoWrap)
                                .font_size(11.5)
                                .color(use_theme().text.secondary)
                        },
                    )
                    Text(
                        format!("Subset: {range}"),
                        test_id: "fonts-range",
                        style: move || TypedStyle::new().font_size(11.5).tabular_nums().color(use_theme().status.accent.text),
                    )
                }
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    label: move || {
                        if busy.get() {
                            "Loading…"
                        } else if handle.get().is_some() {
                            "Unregister font"
                        } else {
                            "Register WOFF2"
                        }
                    },
                    test_id: "fonts-toggle",
                    size: ButtonSize::Sm,
                    variant: move || if handle.get().is_some() { ButtonVariant::Secondary } else { ButtonVariant::Primary },
                    disabled: move || busy.get(),
                    on_press: toggle_font,
                )
                Text(
                    move || status.get(),
                    test_id: "fonts-status",
                    aria: AriaProps::new().live(AriaLive::Polite),
                    style: move || TypedStyle::new().font_size(12.5).color(use_theme().text.secondary),
                )
            }
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("fonts.rs"), "demo")
}

#[component]
pub fn ModuleFontsDemo() -> impl View {
    let url = try_use_docs_state()
        .map(|docs| docs.with_untracked(|s| s.config.resolve_asset_href(MONO_FONT_ASSET)))
        .unwrap_or_else(|| format!("/{MONO_FONT_ASSET}"));
    DemoPanel::new("pg-mod-fonts-root")
        .demo(RuntimeFontLoader::new(url))
        .build()
}

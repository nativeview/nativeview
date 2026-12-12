//! Interactive NativeView UI panel sections for [`super::i18n_devtools_plugin`].

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_reactive::LocalSignal;
use nativeview_view::devtools::kit::{
    dt_badge_reactive, dt_button, dt_chip, dt_empty, dt_kv_reactive, dt_label, dt_row,
    dt_scroll_pane, dt_section, DtPalette,
};
use nativeview_view::devtools::PluginUiContext;
use nativeview_view::{AnyView, For, IntoAnyView, Show};

use super::{
    fallback_chain_tags, sample_dates, I18nChangeCallback, SAMPLE_AMOUNT, SAMPLE_NUMBER,
};
use crate::backend::I18nBackend;
use crate::catalog::Translator;
use crate::format::{Currency, NumberFormatOptions};
use crate::locale::LocaleId;
use crate::pseudo::PseudoLocalizer;

const FALLBACK_LOCALE_PRESETS: [&str; 6] = ["en-US", "de-DE", "fr-FR", "ja-JP", "ar-EG", "he-IL"];

pub(super) fn build_i18n_ui<B: I18nBackend + 'static>(
    tr: Rc<RefCell<Translator<B>>>,
    on_change: I18nChangeCallback<B>,
    ctx: PluginUiContext,
) -> AnyView {
    let rev = LocalSignal::new(0u64);
    let pal = move || ctx.palette();
    let bump = move || rev.set(rev.get().wrapping_add(1));

    dt_scroll_pane(
        pal,
        vec![
            build_locale_section(Rc::clone(&tr), Rc::clone(&on_change), ctx, rev, pal, bump),
            build_pseudo_section(Rc::clone(&tr), on_change, ctx, rev, pal, bump),
            build_catalog_section(Rc::clone(&tr), ctx, rev, pal),
            build_previews_section(Rc::clone(&tr), ctx, rev, pal),
            build_missing_section(tr, ctx, rev, pal, bump),
        ],
    )
    .into_any_view()
}

fn build_locale_section<B: I18nBackend + 'static>(
    tr: Rc<RefCell<Translator<B>>>,
    on_change: I18nChangeCallback<B>,
    ctx: PluginUiContext,
    rev: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
    bump: impl Fn() + Copy + 'static,
) -> AnyView {
    let mut tags: Vec<String> = {
        let guard = tr.borrow();
        let mut list: Vec<String> = guard.catalog().locales().map(LocaleId::canonical_tag).collect();
        let active = guard.locale().canonical_tag();
        if !list.iter().any(|t| t == &active) {
            list.push(active);
        }
        if list.len() <= 1 {
            for preset in FALLBACK_LOCALE_PRESETS {
                if !list.iter().any(|t| t == preset) {
                    list.push(preset.to_owned());
                }
            }
        }
        list
    };
    tags.sort();
    tags.dedup();

    let mut chips: Vec<AnyView> = tags
        .into_iter()
        .map(|tag| {
            let ta = Rc::clone(&tr);
            let tp = Rc::clone(&tr);
            let cb = Rc::clone(&on_change);
            let active_tag = tag.clone();
            let press_tag = tag.clone();
            let mut chip_id = String::with_capacity("i18n-locale-".len() + tag.len());
            chip_id.push_str("i18n-locale-");
            for ch in tag.chars() {
                chip_id.push(ch.to_ascii_lowercase());
            }
            dt_chip(
                chip_id,
                tag,
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    ta.borrow().locale().canonical_tag() == active_tag
                },
                pal,
                move || {
                    if let Ok(loc) = LocaleId::parse(&press_tag) {
                        let mut guard = tp.borrow_mut();
                        guard.set_locale(loc);
                        cb(&guard);
                    }
                    bump();
                },
            )
        })
        .collect();

    let t_dir = Rc::clone(&tr);
    let t_col = Rc::clone(&tr);
    chips.push(dt_badge_reactive(
        move || {
            let _ = (rev.get(), ctx.refresh_tick.get());
            if t_dir.borrow().is_rtl() {
                "RTL".to_owned()
            } else {
                "LTR".to_owned()
            }
        },
        move || {
            let _ = (rev.get(), ctx.refresh_tick.get());
            let p = pal();
            if t_col.borrow().is_rtl() {
                (p.warn, p.warn_bg)
            } else {
                (p.success, p.success_bg)
            }
        },
    ));

    let t_loc = Rc::clone(&tr);
    let t_def = Rc::clone(&tr);
    let t_chain = Rc::clone(&tr);
    dt_section(
        "Locale & Direction",
        pal,
        vec![
            dt_row(chips),
            dt_kv_reactive(
                "Active Locale",
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    t_loc.borrow().locale().canonical_tag()
                },
                pal,
            ),
            dt_kv_reactive(
                "Default Fallback",
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    t_def.borrow().catalog().default_locale().canonical_tag()
                },
                pal,
            ),
            dt_kv_reactive(
                "Fallback Chain",
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    fallback_chain_tags(&t_chain.borrow()).join(" -> ")
                },
                pal,
            ),
        ],
    )
    .into_any_view()
}

fn build_pseudo_section<B: I18nBackend + 'static>(
    tr: Rc<RefCell<Translator<B>>>,
    on_change: I18nChangeCallback<B>,
    ctx: PluginUiContext,
    rev: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
    bump: impl Fn() + Copy + 'static,
) -> AnyView {
    let t_active = Rc::clone(&tr);
    let t_press = Rc::clone(&tr);
    let t_badge = Rc::clone(&tr);
    let t_badge_c = Rc::clone(&tr);
    let t_sample = Rc::clone(&tr);

    dt_section(
        "Pseudo-Localization QA",
        pal,
        vec![
            dt_row(vec![
                dt_chip(
                    "i18n-pseudo-toggle",
                    "Pseudo-localize",
                    move || {
                        let _ = (rev.get(), ctx.refresh_tick.get());
                        t_active.borrow().is_pseudo_localize()
                    },
                    pal,
                    move || {
                        let mut guard = t_press.borrow_mut();
                        let next = !guard.is_pseudo_localize();
                        guard.set_pseudo_localize(next);
                        on_change(&guard);
                        bump();
                    },
                ),
                dt_badge_reactive(
                    move || {
                        let _ = (rev.get(), ctx.refresh_tick.get());
                        if t_badge.borrow().is_pseudo_localize() {
                            "QA ON".to_owned()
                        } else {
                            "OFF".to_owned()
                        }
                    },
                    move || {
                        let _ = (rev.get(), ctx.refresh_tick.get());
                        let p = pal();
                        if t_badge_c.borrow().is_pseudo_localize() {
                            (p.warn, p.warn_bg)
                        } else {
                            (p.text_muted, p.bg_elevated)
                        }
                    },
                ),
            ]),
            dt_kv_reactive(
                "Preview",
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    if t_sample.borrow().is_pseudo_localize() {
                        PseudoLocalizer::default().transform("Save settings")
                    } else {
                        "Save settings".to_owned()
                    }
                },
                pal,
            ),
        ],
    )
    .into_any_view()
}

fn build_catalog_section<B: I18nBackend + 'static>(
    tr: Rc<RefCell<Translator<B>>>,
    ctx: PluginUiContext,
    rev: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let locales: Vec<LocaleId> = tr.borrow().catalog().locales().cloned().collect();
    if locales.is_empty() {
        return dt_section(
            "Catalog Locales",
            pal,
            vec![dt_empty("No translation bundles loaded in catalog.", pal)],
        )
        .into_any_view();
    }

    let rows: Vec<AnyView> = locales
        .into_iter()
        .map(|loc| {
            let tag = loc.canonical_tag();
            let t_row = Rc::clone(&tr);
            dt_kv_reactive(
                tag,
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    let guard = t_row.borrow();
                    let count = guard.catalog().key_count(&loc);
                    let missing = guard.catalog().missing_keys(&loc).len();
                    if missing > 0 {
                        format!("{count} keys ({missing} missing)")
                    } else {
                        format!("{count} keys")
                    }
                },
                pal,
            )
        })
        .collect();

    dt_section("Catalog Locales", pal, rows).into_any_view()
}

fn build_previews_section<B: I18nBackend + 'static>(
    tr: Rc<RefCell<Translator<B>>>,
    ctx: PluginUiContext,
    rev: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let t_date = Rc::clone(&tr);
    let t_num = Rc::clone(&tr);
    let t_usd = Rc::clone(&tr);
    let t_eur = Rc::clone(&tr);

    dt_section(
        "Formatting Previews",
        pal,
        vec![
            dt_kv_reactive(
                "Date (2026-03-15)",
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    let (short, medium) = sample_dates(&t_date.borrow());
                    format!("{short} · {medium}")
                },
                pal,
            ),
            dt_kv_reactive(
                "Number",
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    t_num
                        .borrow()
                        .format_number(SAMPLE_NUMBER, NumberFormatOptions::default())
                },
                pal,
            ),
            dt_kv_reactive(
                "Currency (USD)",
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    t_usd
                        .borrow()
                        .format_currency(SAMPLE_AMOUNT, Currency::Usd.as_code())
                },
                pal,
            ),
            dt_kv_reactive(
                "Currency (EUR)",
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    t_eur
                        .borrow()
                        .format_currency(SAMPLE_AMOUNT, Currency::Eur.as_code())
                },
                pal,
            ),
        ],
    )
    .into_any_view()
}

fn build_missing_section<B: I18nBackend + 'static>(
    tr: Rc<RefCell<Translator<B>>>,
    ctx: PluginUiContext,
    rev: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
    bump: impl Fn() + Copy + 'static,
) -> AnyView {
    let t_count = Rc::clone(&tr);
    let t_count_c = Rc::clone(&tr);
    let t_clear = Rc::clone(&tr);
    let t_empty = Rc::clone(&tr);
    let t_list = Rc::clone(&tr);

    let header = dt_row(vec![
        dt_badge_reactive(
            move || {
                let _ = (rev.get(), ctx.refresh_tick.get());
                let n = t_count.borrow().missing_diagnostics().len();
                format!("{n} missing")
            },
            move || {
                let _ = (rev.get(), ctx.refresh_tick.get());
                let p = pal();
                if t_count_c.borrow().missing_diagnostics().is_empty() {
                    (p.success, p.success_bg)
                } else {
                    (p.error, p.error_bg)
                }
            },
        ),
        dt_button("i18n-clear-missing", "Clear", pal, move || {
            t_clear.borrow().clear_diagnostics();
            bump();
        }),
    ]);

    let list_view = Show::new(
        move || {
            let _ = (rev.get(), ctx.refresh_tick.get());
            !t_empty.borrow().missing_diagnostics().is_empty()
        },
        move || {
            let t_each = Rc::clone(&t_list);
            For::new(
                move || {
                    let _ = (rev.get(), ctx.refresh_tick.get());
                    t_each
                        .borrow()
                        .missing_diagnostics()
                        .into_iter()
                        .enumerate()
                        .map(|(idx, d)| {
                            let tried: Vec<String> =
                                d.tried_locales.iter().map(LocaleId::canonical_tag).collect();
                            (
                                idx,
                                d.key,
                                format!("{} [{}]", d.requested_locale, tried.join(" -> ")),
                            )
                        })
                        .collect::<Vec<_>>()
                },
                |(idx, key, _)| (*idx, key.clone()),
                move |row_sig| {
                    dt_label(
                        move || row_sig.with(|(_, key, meta)| format!("{key} — {meta}")),
                        pal,
                    )
                },
            )
            .into_any_view()
        },
    )
    .fallback(move || dt_empty("No missing translation keys recorded.", pal))
    .into_any_view();

    dt_section("Missing-Key Diagnostics", pal, vec![header, list_view]).into_any_view()
}

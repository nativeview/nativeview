//! Opt-in i18n DevTools plugin (`nv.i18n`, `devtools` feature).
//!
//! Wraps a shared `Rc<RefCell<Translator<B>>>` to expose a live NativeView DevTools tab and
//! headless `snapshot` / `invoke` actions for locale switching, RTL inspection, catalog coverage,
//! pseudo-localization QA mode, formatting previews, and missing-key diagnostics.

mod panel;

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_engine::devtools::{DevToolsPluginMeta, PluginValue};
use nativeview_view::devtools::{
    plugin_action, plugin_arg_bool, plugin_arg_str, plugin_param, ViewDevToolsPlugin,
};

use crate::backend::I18nBackend;
use crate::catalog::Translator;
use crate::format::{CalendarDate, Currency, DateStyle, NumberFormatOptions};
use crate::locale::LocaleId;

pub(super) const SAMPLE_DATE: (i32, u8, u8) = (2026, 3, 15);
pub(super) const SAMPLE_NUMBER: f64 = 1_234_567.89;
pub(super) const SAMPLE_AMOUNT: f64 = 1299.50;

pub(super) type I18nChangeCallback<B> = Rc<dyn Fn(&Translator<B>)>;

/// Constructs the `"nv.i18n"` (`"i18n"`) [`ViewDevToolsPlugin`] bound to `translator`.
pub fn i18n_devtools_plugin<B: I18nBackend + 'static>(
    translator: Rc<RefCell<Translator<B>>>,
) -> ViewDevToolsPlugin {
    i18n_devtools_plugin_with_callback(translator, |_| {})
}

/// Constructs the `"nv.i18n"` [`ViewDevToolsPlugin`] bound to `translator`, invoking `on_change`
/// whenever DevTools switches the active locale or toggles pseudo-localization mode.
pub fn i18n_devtools_plugin_with_callback<B: I18nBackend + 'static>(
    translator: Rc<RefCell<Translator<B>>>,
    on_change: impl Fn(&Translator<B>) + 'static,
) -> ViewDevToolsPlugin {
    let on_change: I18nChangeCallback<B> = Rc::new(on_change);
    let ui_tr = Rc::clone(&translator);
    let ui_cb = Rc::clone(&on_change);
    let snap_tr = Rc::clone(&translator);
    let act_tr = Rc::clone(&translator);
    let act_cb = Rc::clone(&on_change);

    ViewDevToolsPlugin::new(i18n_plugin_meta(), move |ctx| {
        panel::build_i18n_ui(Rc::clone(&ui_tr), Rc::clone(&ui_cb), ctx)
    })
    .with_snapshot(move |_ctx| build_snapshot(&snap_tr.borrow()))
    .with_action_handler(move |action, args, _ctx| {
        invoke_action(&mut act_tr.borrow_mut(), act_cb.as_ref(), action, args)
    })
}

fn i18n_plugin_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: "nv.i18n".into(),
        title: "i18n".into(),
        category: "localization".into(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            plugin_action(
                "set_locale",
                "Switches the active Translator BCP-47 locale.",
                vec![plugin_param(
                    "tag",
                    "string",
                    true,
                    "BCP-47 locale tag (e.g. en-US, de-DE, ar-EG)",
                )],
            ),
            plugin_action(
                "set_pseudo",
                "Enables or disables pseudo-localization QA mode.",
                vec![plugin_param(
                    "enabled",
                    "bool",
                    true,
                    "true to enable pseudo-localization",
                )],
            ),
            plugin_action(
                "lookup_key",
                "Looks up and formats a translation key using the active locale and fallback chain.",
                vec![plugin_param(
                    "key",
                    "string",
                    true,
                    "Catalog message key to resolve",
                )],
            ),
            plugin_action(
                "clear_missing_keys",
                "Clears all recorded missing-key diagnostics on the Translator.",
                vec![],
            ),
        ],
    }
}

fn build_snapshot<B: I18nBackend>(tr: &Translator<B>) -> PluginValue {
    let locale_tag = tr.locale().canonical_tag();
    let default_tag = tr.catalog().default_locale().canonical_tag();
    let chain = fallback_chain_tags(tr);
    let locales: Vec<PluginValue> = tr
        .catalog()
        .locales()
        .map(|loc| {
            PluginValue::map([
                ("tag", PluginValue::str(loc.canonical_tag())),
                ("key_count", PluginValue::Int(tr.catalog().key_count(loc) as i64)),
                (
                    "missing_count",
                    PluginValue::Int(tr.catalog().missing_keys(loc).len() as i64),
                ),
            ])
        })
        .collect();

    let missing: Vec<PluginValue> = tr
        .missing_diagnostics()
        .into_iter()
        .map(|d| {
            PluginValue::map([
                ("key", PluginValue::Str(d.key)),
                (
                    "requested_locale",
                    PluginValue::str(d.requested_locale.canonical_tag()),
                ),
                (
                    "tried_locales",
                    PluginValue::list(
                        d.tried_locales
                            .into_iter()
                            .map(|l| PluginValue::str(l.canonical_tag())),
                    ),
                ),
            ])
        })
        .collect();

    let (date_short, date_medium) = sample_dates(tr);
    let number_preview = tr.format_number(SAMPLE_NUMBER, NumberFormatOptions::default());
    let currency_usd = tr.format_currency(SAMPLE_AMOUNT, Currency::Usd.as_code());
    let currency_eur = tr.format_currency(SAMPLE_AMOUNT, Currency::Eur.as_code());

    PluginValue::map([
        ("locale", PluginValue::Str(locale_tag)),
        ("default_locale", PluginValue::Str(default_tag)),
        ("direction", PluginValue::str(tr.text_direction().as_str())),
        ("is_rtl", PluginValue::Bool(tr.is_rtl())),
        (
            "fallback_chain",
            PluginValue::list(chain.into_iter().map(PluginValue::Str)),
        ),
        ("pseudo_localize", PluginValue::Bool(tr.is_pseudo_localize())),
        ("locales", PluginValue::List(locales)),
        ("missing_keys", PluginValue::List(missing)),
        (
            "previews",
            PluginValue::map([
                ("date_short", PluginValue::Str(date_short)),
                ("date_medium", PluginValue::Str(date_medium)),
                ("number", PluginValue::Str(number_preview)),
                ("currency_usd", PluginValue::Str(currency_usd)),
                ("currency_eur", PluginValue::Str(currency_eur)),
            ]),
        ),
    ])
}

fn invoke_action<B: I18nBackend>(
    tr: &mut Translator<B>,
    on_change: &dyn Fn(&Translator<B>),
    action: &str,
    args: &[(String, PluginValue)],
) -> Result<PluginValue, String> {
    match action {
        "set_locale" => {
            let tag = plugin_arg_str(args, "tag")?;
            let loc = LocaleId::parse(tag.trim()).map_err(|e| e.to_string())?;
            tr.set_locale(loc);
            on_change(tr);
            Ok(PluginValue::map([
                ("locale", PluginValue::str(tr.locale().canonical_tag())),
                ("direction", PluginValue::str(tr.text_direction().as_str())),
                ("is_rtl", PluginValue::Bool(tr.is_rtl())),
            ]))
        }
        "set_pseudo" => {
            let enabled = plugin_arg_bool(args, "enabled")?;
            tr.set_pseudo_localize(enabled);
            on_change(tr);
            Ok(PluginValue::map([(
                "pseudo_localize",
                PluginValue::Bool(tr.is_pseudo_localize()),
            )]))
        }
        "lookup_key" => {
            let key = plugin_arg_str(args, "key")?;
            match tr.catalog().lookup_with_trace(tr.locale(), key) {
                Ok((resolved_locale, template)) => {
                    let resolved_tag = resolved_locale.canonical_tag();
                    let template_owned = template.to_owned();
                    let (formatted, format_error) = match tr.try_t(key, &()) {
                        Ok(s) => (PluginValue::Str(s), PluginValue::Null),
                        Err(err) => (PluginValue::Null, PluginValue::str(err.to_string())),
                    };
                    Ok(PluginValue::map([
                        ("key", PluginValue::str(key)),
                        ("found", PluginValue::Bool(true)),
                        ("resolved_locale", PluginValue::Str(resolved_tag)),
                        ("template", PluginValue::Str(template_owned)),
                        ("formatted", formatted),
                        ("format_error", format_error),
                    ]))
                }
                Err(diag) => {
                    let _ = tr.try_t(key, &());
                    let tried = diag
                        .tried_locales
                        .into_iter()
                        .map(|l| PluginValue::str(l.canonical_tag()));
                    Ok(PluginValue::map([
                        ("key", PluginValue::str(key)),
                        ("found", PluginValue::Bool(false)),
                        ("resolved_locale", PluginValue::Null),
                        ("template", PluginValue::Null),
                        ("formatted", PluginValue::Null),
                        ("tried_locales", PluginValue::list(tried)),
                    ]))
                }
            }
        }
        "clear_missing_keys" => {
            let cleared = tr.missing_diagnostics().len();
            tr.clear_diagnostics();
            Ok(PluginValue::map([(
                "cleared",
                PluginValue::Int(cleared as i64),
            )]))
        }
        other => Err(format!("unknown nv.i18n action `{other}`")),
    }
}

pub(super) fn fallback_chain_tags<B: I18nBackend>(tr: &Translator<B>) -> Vec<String> {
    tr.locale()
        .fallback_chain(Some(tr.catalog().default_locale()))
        .into_iter()
        .map(|l| l.canonical_tag())
        .collect()
}

pub(super) fn sample_dates<B: I18nBackend>(tr: &Translator<B>) -> (String, String) {
    match CalendarDate::new(SAMPLE_DATE.0, SAMPLE_DATE.1, SAMPLE_DATE.2) {
        Ok(d) => (
            tr.format_date(d, DateStyle::Short),
            tr.format_date(d, DateStyle::Medium),
        ),
        Err(_) => (String::new(), String::new()),
    }
}

//! Compiled source for the code blocks on `docs/content/guides/graphiql-interop.mdx`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_backend_web::{WebBackend, WebTableRegistry};
use nativeview_reactive::Signal;
use nativeview_style::TypedStyle;
use nativeview_ui::prelude::*;
use nativeview_view::{AriaProps, Prop, View, component, table_effect, view};
use nativeview_web_element::{WebElement, WebElementAttrs};
use nativeview_web_element_web::WebElementWebSystem;

// region: graphiql_component
#[component]
pub fn GraphiqlExplorer(endpoint: Prop<String>, initial_query: Prop<String>) -> impl View {
    let endpoint = endpoint.into_copy();
    let initial_query = initial_query.into_copy();
    let auth_header = Signal::new(String::new());

    let mount_custom_element = table_effect(
        move || {
            let theme = use_theme();
            let polarity = if theme.is_dark() { "dark" } else { "light" };
            (endpoint.get(), initial_query.get(), auth_header.get(), polarity)
        },
        move |tx, node, (cur_endpoint, cur_query, cur_token, cur_polarity)| {
            let mut pairs = vec![
                ("endpoint".to_owned(), cur_endpoint.clone()),
                ("default-query".to_owned(), cur_query.clone()),
                ("theme".to_owned(), (*cur_polarity).to_owned()),
            ];
            if !cur_token.is_empty() {
                pairs.push(("auth-token".to_owned(), cur_token.clone()));
            }
            let attrs = WebElementAttrs::from_pairs(pairs);
            tx.edit::<WebElement>(node)
                .tag("nv-graphiql-host")
                .classes("graphiql-surface")
                .attrs(Some(&attrs));
        },
    );

    view! {
        Col(nv_style: TypedStyle::col().width_pct(100.0).gap(12.0)) {
            Row(nv_style: TypedStyle::row().align(FlexAlign::Center).justify(FlexJustify::SpaceBetween)) {
                Text(
                    "API explorer",
                    style: TypedStyle::new().font_size(16.0).font_weight(600),
                )
                Button(
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| auth_header.set("Bearer demo-token".to_owned()),
                ) {
                    Text("Attach demo token")
                }
            }
            Node(
                test_id: "graphiql-host",
                aria: AriaProps::new().label("Interactive GraphQL explorer"),
                with: mount_custom_element,
                style: TypedStyle::new().width_pct(100.0).height_px(560.0),
            )
        }
    }
}
// endregion: graphiql_component

// region: graphiql_web_system
pub fn register_explorer_web_systems(registry: &mut WebTableRegistry) {
    registry.register(WebElementWebSystem);
}

pub fn build_explorer_web_backend() -> WebBackend {
    let mut backend = WebBackend::new();
    register_explorer_web_systems(backend.table_registry_mut());
    backend
}
// endregion: graphiql_web_system

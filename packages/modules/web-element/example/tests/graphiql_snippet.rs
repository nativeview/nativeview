#[path = "../../../../../examples/nativeview-docs-site/snippets/graphiql_interop.rs"]
mod graphiql_interop;

use nativeview_ui::prelude::*;
use nativeview_view::{ReactiveSurface, view};

#[test]
fn graphiql_snippet_renders_custom_element_and_attributes() {
    let store = ReactiveSurface::render_to_store(|| {
        view! {
            UiProvider {
                graphiql_interop::GraphiqlExplorer(
                    endpoint: "https://api.example.com/graphql".to_owned(),
                    initial_query: "{ viewer { id email } }".to_owned(),
                )
            }
        }
    });

    let backend = graphiql_interop::build_explorer_web_backend();
    let html = backend.render_html(&store);
    assert!(
        html.contains("<nv-graphiql-host "),
        "expected <nv-graphiql-host> tag in SSR output, got: {html}"
    );
    assert!(
        html.contains("endpoint=\"https://api.example.com/graphql\""),
        "expected endpoint attribute in SSR output, got: {html}"
    );
    assert!(
        html.contains("theme=\"light\"") || html.contains("theme=\"dark\""),
        "expected theme attribute in SSR output, got: {html}"
    );
}

//! Whether a component body is static.

use proc_macro2::{TokenStream, TokenTree};

/// Conservatively scans a `#[component]` function body for reactive hook calls, signal/effect
/// constructors, or context/trait reads so components with side effects or ambient reactive
/// subscriptions always report `View::IS_STATIC == false`.
pub(super) fn block_has_reactive_hooks(block: &syn::Block) -> bool {
    stream_has_reactive_ident(quote::ToTokens::to_token_stream(block))
}

fn stream_has_reactive_ident(ts: TokenStream) -> bool {
    for tt in ts {
        match tt {
            TokenTree::Ident(id) => {
                if matches!(
                    id.to_string().as_str(),
                    "use_signal"
                        | "use_memo"
                        | "use_effect"
                        | "use_resource"
                        | "use_context"
                        | "try_use_context"
                        | "provide_context"
                        | "provide_context_in_scope"
                        | "use_trait"
                        | "use_trait_store"
                        | "use_theme"
                        | "use_theme_scope"
                        | "use_theme_values"
                        | "use_token"
                        | "use_length_token"
                        | "use_style_env"
                        | "use_node_ref"
                        | "use_node_rect"
                        | "use_controlled_signal"
                        | "use_shortcut"
                        | "use_safe_area_insets"
                        | "use_display_cutout"
                        | "create_signal"
                        | "create_effect"
                        | "create_effect_in_scope"
                        | "create_effect_with_payload_in_scope"
                        | "create_memo"
                        | "create_resource"
                        | "on_cleanup"
                        | "on_node_cleanup"
                        | "on_node_cleanup_in_scope"
                        | "on_mount"
                        | "on_activate"
                        | "on_activate_in_scope"
                        | "Signal"
                        | "LocalSignal"
                        | "SharedSignal"
                        | "Memo"
                        | "Effect"
                ) {
                    return true;
                }
            }
            TokenTree::Group(g) if stream_has_reactive_ident(g.stream()) => return true,
            _ => {}
        }
    }
    false
}

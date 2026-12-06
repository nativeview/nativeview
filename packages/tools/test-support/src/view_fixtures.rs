//! Synthetic `view!` source files for hot-reload differ benchmarks and allocation budgets.

/// A `.rs` source of about `lines` lines: one `fn` per 10 lines, each a `view!` panel with a typed
/// style, a text, a node with literal props, and a press handler.
pub fn synthetic_view_source(lines: usize) -> String {
    let mut out = String::with_capacity(lines * 48);
    for i in 0..lines / 10 {
        out.push_str(&format!(
            "fn panel_{i}(count: Signal<i32>) -> impl View {{\n    view! {{\n        Node(style: TypedStyle::col().padding(8.0).gap(4.0).bg(ColorRgba::rgb(15, 23, 42))) {{\n            Text(\"Panel {i}\")\n            Node(test_id: \"panel-{i}\", opacity: 0.5)\n            Node(on_press: move |_| count.set(count.get() * 2)) {{\n                \"Press {i}\"\n            }}\n        }}\n    }}\n}}\n"
        ));
    }
    out
}

/// `src` with the last occurrence of `from` replaced by `to`.
///
/// # Panics
/// When `from` does not occur in `src`.
pub fn replace_last(src: &str, from: &str, to: &str) -> String {
    let at = src.rfind(from).expect("replace_last pattern present in source");
    format!("{}{to}{}", &src[..at], &src[at + from.len()..])
}

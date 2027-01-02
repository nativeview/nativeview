//! `[INV:web-no-dom-readback]` and `[INV:web-plugin-dom-ownership]`: the web backend's live DOM
//! sync and the `modules/*/web` systems never read DOM state back to decide a write, and module
//! systems never write state the core owns on the elements it mounts.
//!
//! The backend owns the elements it mounts; what it last wrote is recorded in its `DomShadow`
//! (and each plugin keeps its own state in Rust), so a write needs no DOM getter. Every Rust file
//! of `packages/backends/web/src` and `packages/modules/*/web/src` is scanned with `syn` for DOM
//! getters, as method calls, UFCS calls (`Element::get_attribute(&el, ..)`) and inside macro
//! arguments, and every `inline_js` string for getter calls, except the reads [`ALLOWED_READS`]
//! names with their reason (browser-owned state: focus, scroll, events, layout; one-time SSR
//! adoption). Module files may not write the core's `class` / `style` / core attribute names
//! either, except [`ALLOWED_CORE_WRITES`] (elements the module creates itself).
//!
//! Getter names that equal `NodeStore` row accessors used in the same files (`id`, `hidden`,
//! `draggable`, `tab_index`, `title`, and `str::matches`) cannot be told apart without types and
//! are not scanned.

use syn::visit::{self, Visit};
use syn::{ExprCall, ExprMethodCall, ImplItemFn, ItemFn, ItemMod};

use crate::{is_cfg_test_attr, RepoIndex, Violation};

const BACKEND_SRC: &str = "packages/backends/web/src/";

/// DOM getters by `(method, argument count)`; the count tells them from same-named Rust methods
/// (`slot_data.inner_html(node)`, `sys.tag_name(store, node)`, `store.first_child(id)`).
pub const DOM_READS: &[(&str, usize)] = &[
    ("get_attribute", 1),
    ("get_attribute_ns", 2),
    ("get_attribute_names", 0),
    ("get_attribute_node", 1),
    ("has_attribute", 1),
    ("has_attribute_ns", 2),
    ("has_attributes", 0),
    ("attributes", 0),
    ("dataset", 0),
    ("text_content", 0),
    ("node_value", 0),
    ("whole_text", 0),
    ("tag_name", 0),
    ("local_name", 0),
    ("class_name", 0),
    ("inner_html", 0),
    ("outer_html", 0),
    ("inner_text", 0),
    ("get_property_value", 1),
    ("css_text", 0),
    ("first_child", 0),
    ("last_child", 0),
    ("next_sibling", 0),
    ("previous_sibling", 0),
    ("node_type", 0),
    ("child_nodes", 0),
];

/// Getter calls in `inline_js` strings.
pub const JS_READS: &[&str] = &[
    "getAttribute(",
    "getAttributeNS(",
    "getAttributeNames(",
    "getAttributeNode(",
    "hasAttribute(",
    "classList.contains(",
];

/// `(path or path prefix, function or "" for the whole file, why)`.
pub const ALLOWED_READS: &[(&str, &str, &str)] = &[
    ("packages/backends/web/src/hydrate/", "", "adopts SSR markup: reads it once, before the first sync"),
    ("packages/backends/web/src/events/", "", "event handlers read browser-owned state (targets, values, modifiers)"),
    ("packages/backends/web/src/document_host/", "", "multi-surface host discovery reads the mount containers' surface markers"),
    ("packages/backends/web/src/wasm/focus_recovery.rs", "", "focus is browser-owned state"),
    ("packages/backends/web/src/wasm/theme_color.rs", "authored_theme_color", "reads host-authored <meta name=\"theme-color\"> media and content attributes"),
    ("packages/backends/web/src/wasm/theme_color.rs", "body_background_color", "reads browser-computed background-color of <body>/<html> for document chrome"),
    ("packages/backends/web/src/wasm/scroll_dom/fading_edge.rs", "probe_overlay_scrollbars", "reads the attribute a page sets on <html> when it styles its own scrollbars"),
    ("packages/backends/web/src/wasm/scroll_dom/fading_edge.rs", "parse_computed_fe_px", "the computed width of a fade is browser-owned layout"),
    ("packages/modules/context-menu/web/src/wasm/mod.rs", "declares_color_scheme", "reads the browser-computed color-scheme the page chose, for `light-dark()`"),
    ("packages/backends/web/src/wasm/mod.rs", "", "control `.value` is user input (hydration reconciles it)"),
    ("packages/backends/web/src/wasm/dom.rs", "attach_into", "reads the host-authored surface scope once at mount, before any sync"),
    ("packages/backends/web/src/wasm/inline.rs", "canonicalize_own_text", "shapes an adopted element's child nodes once"),
    ("packages/backends/web/src/wasm/element.rs", "apply_class_diff", "write-only: `classList` add/remove apply the diff of the class strings the shadow recorded (ADR-019 custom elements keep their own tokens); no token is read back"),
    ("packages/modules/inspector/web/src/", "", "the inspector inspects the live DOM by design"),
    ("packages/modules/tv/web/src/dom/", "", "D-Pad navigation ranks focusable candidates of the whole document, foreign markup included"),
    ("packages/modules/web-html/web/src/overlay.rs", "", "dialog / popover open state is browser-owned (Escape, light dismiss, form submit)"),
    ("packages/modules/island/web/src/loader.rs", "", "the island loader bootstraps islands from server markup"),
    ("packages/modules/native-component/web/src/wasm.rs", "component_event", "event bridge: identifies the dispatching element"),
    ("packages/modules/charts/web/src/lib.rs", "", "selection events resolve and restyle the tiles of the chart's own inner SVG markup"),
    ("packages/modules/text-input/web/src/rich/", "", "a `contenteditable` field: input methods, spell checkers and translators write into it (ADR-019)"),
    ("packages/modules/image/web/src/capture/dom.rs", "", "a picture of the page is made from the live DOM and its style sheets, foreign markup included"),
    ("packages/modules/image/web/src/emulation.rs", "px", "computed border and padding widths are browser-owned layout"),
];

/// `(path or path prefix, why)`: module files that write `class` / `style` / core attribute names
/// on elements they create themselves (not node elements).
pub const ALLOWED_CORE_WRITES: &[(&str, &str)] = &[
    ("packages/modules/inspector/web/src/", "styles the inspector's own overlay chrome, not node elements"),
    ("packages/modules/charts/web/src/lib.rs", "sets aria-pressed on the legend tiles it renders inside the node"),
    ("packages/modules/context-menu/web/src/wasm/mod.rs", "creates, labels and positions its own top-layer popover panel and stylesheet (body children, not node elements)"),
    ("packages/modules/context-menu/web/src/wasm/cascade.rs", "creates, labels and positions its own cascading submenu popover panel"),
    ("packages/modules/segmented-control/web/src/dom.rs", "patches aria-checked, tabindex and disabled on the segment buttons of its own inner HTML (`patch_inner_html`), not node elements"),
    ("packages/modules/stepper/web/src/dom.rs", "patches tabindex and disabled on the two buttons of its own inner HTML (`patch_inner_html`), not node elements"),
    ("packages/modules/haptics/web/src/overlay.rs", "configures aria-hidden, tabindex, and inline style on its own detached <label><input switch> decoration elements"),
    ("packages/modules/text-input/web/src/rich/dom.rs", "the runs of formatted text the field creates itself"),
];

/// Attribute names the core sync owns on every element it mounts.
fn is_core_owned(name: &str) -> bool {
    matches!(
        name,
        "class" | "style" | "id" | "slot" | "tabindex" | "disabled" | "draggable" | "autofocus"
            | "role" | "data-testid" | "data-nv-overlay" | "data-nv-capture" | "data-nv-keep-focus"
    ) || name.starts_with("aria-")
}

fn is_scanned(rel: &str) -> bool {
    let module_web = rel.starts_with("packages/modules/")
        && rel.split('/').nth(3) == Some("web")
        && rel.split('/').nth(4) == Some("src");
    (rel.starts_with(BACKEND_SRC) || module_web)
        && rel.ends_with(".rs")
        && !rel.ends_with("tests.rs")
        && !rel.ends_with("_test.rs")
        && !rel.contains("/tests/")
}

fn allowed_read(rel: &str, func: &str) -> bool {
    ALLOWED_READS
        .iter()
        .any(|&(p, f, _)| (rel == p || (p.ends_with('/') && rel.starts_with(p))) && (f.is_empty() || f == func))
}

/// DOM reads (and, for module files, core-owned writes) in `ast` outside `#[cfg(test)]`.
pub fn scan_dom_access(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    struct Scan<'a> {
        rel: &'a str,
        raw: &'a str,
        func: String,
        check_writes: bool,
        out: &'a mut Vec<Violation>,
    }

    impl Scan<'_> {
        fn push(&mut self, line: usize, reason: String) {
            self.out.push(Violation::at(self.rel, self.raw, line, reason));
        }

        fn read(&mut self, name: &str, argc: usize, line: usize) {
            if DOM_READS.iter().any(|&(m, n)| m == name && n == argc) && !allowed_read(self.rel, &self.func) {
                self.push(line, format!("DOM read-back `{name}` outside browser-owned state: keep the state in Rust ([INV:web-no-dom-readback])"));
            }
        }

        fn write(&mut self, node: &ExprMethodCall) {
            let name = node.method.to_string();
            let line = node.method.span().start().line;
            let core_literal = || match node.args.first() {
                Some(syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. })) => is_core_owned(&s.value()),
                _ => false,
            };
            let on_style = || matches!(&*node.receiver, syn::Expr::MethodCall(r) if r.method == "style" && r.args.is_empty());
            let hit = match name.as_str() {
                "set_property" | "remove_property" | "set_css_text" => on_style(),
                "class_list" => node.args.is_empty(),
                "set_class_name" => true,
                "set_attribute" | "remove_attribute" | "toggle_attribute" => core_literal(),
                _ => false,
            };
            if hit {
                self.push(line, format!("module system writes core-owned element state via `{name}`: contribute it through `write_inline_css` / `ctx.set_attr` instead ([INV:web-plugin-dom-ownership])"));
            }
        }

        fn macro_args(&mut self, mac: &syn::Macro) {
            if let Ok(args) = mac.parse_body_with(syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated) {
                for e in &args {
                    self.visit_expr(e);
                }
            }
        }

        fn inline_js(&mut self, attrs: &[syn::Attribute]) {
            if allowed_read(self.rel, "") {
                return;
            }
            for attr in attrs.iter().filter(|a| a.path().is_ident("wasm_bindgen")) {
                let _ = attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("inline_js") {
                        let js: syn::LitStr = meta.value()?.parse()?;
                        let text = js.value();
                        if let Some(getter) = JS_READS.iter().find(|g| text.contains(*g)) {
                            let line = js.span().start().line;
                            self.push(line, format!("`{getter}` in inline JS: DOM read-back ([INV:web-no-dom-readback])"));
                        }
                    } else if meta.input.peek(syn::Token![=]) {
                        let _: syn::Expr = meta.value()?.parse()?;
                    }
                    Ok(())
                });
            }
        }
    }

    impl<'ast> Visit<'ast> for Scan<'_> {
        fn visit_item_mod(&mut self, node: &'ast ItemMod) {
            if !is_cfg_test_attr(&node.attrs) {
                visit::visit_item_mod(self, node);
            }
        }

        fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
            if !is_cfg_test_attr(&node.attrs) {
                visit::visit_item_impl(self, node);
            }
        }

        fn visit_item_foreign_mod(&mut self, node: &'ast syn::ItemForeignMod) {
            self.inline_js(&node.attrs);
            visit::visit_item_foreign_mod(self, node);
        }

        fn visit_item_fn(&mut self, node: &'ast ItemFn) {
            if !is_cfg_test_attr(&node.attrs) {
                let outer = std::mem::replace(&mut self.func, node.sig.ident.to_string());
                visit::visit_item_fn(self, node);
                self.func = outer;
            }
        }

        fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
            if !is_cfg_test_attr(&node.attrs) {
                let outer = std::mem::replace(&mut self.func, node.sig.ident.to_string());
                visit::visit_impl_item_fn(self, node);
                self.func = outer;
            }
        }

        fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
            let name = node.method.to_string();
            self.read(&name, node.args.len(), node.method.span().start().line);
            // `classList` itself is the write API; `.contains()` on it reads the class list.
            if name == "contains"
                && matches!(&*node.receiver, syn::Expr::MethodCall(r) if r.method == "class_list")
                && !allowed_read(self.rel, &self.func)
            {
                let line = node.method.span().start().line;
                self.push(line, "DOM read-back `class_list().contains`: keep the state in Rust ([INV:web-no-dom-readback])".to_owned());
            }
            if self.check_writes {
                self.write(node);
            }
            visit::visit_expr_method_call(self, node);
        }

        fn visit_expr_call(&mut self, node: &'ast ExprCall) {
            // UFCS: `Element::get_attribute(&el, name)`: the receiver is the first argument.
            if let syn::Expr::Path(p) = &*node.func
                && p.path.segments.len() > 1
                && let Some(last) = p.path.segments.last()
            {
                self.read(&last.ident.to_string(), node.args.len().saturating_sub(1), last.ident.span().start().line);
            }
            visit::visit_expr_call(self, node);
        }

        fn visit_macro(&mut self, node: &'ast syn::Macro) {
            self.macro_args(node);
        }
    }

    let check_writes =
        rel.starts_with("packages/modules/") && !ALLOWED_CORE_WRITES.iter().any(|&(p, _)| rel == p || (p.ends_with('/') && rel.starts_with(p)));
    let mut scan = Scan { rel, raw, func: String::new(), check_writes, out };
    scan.inline_js(&ast.attrs);
    scan.visit_file(ast);
}

/// [`scan_dom_access`] over every scanned file of `idx`.
pub fn check_web_dom_access(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    let mut scanned = 0usize;
    for rel in idx.tracked.iter().filter(|r| is_scanned(r)) {
        let Some(raw) = idx.read_text(rel) else { continue };
        match syn::parse_file(&raw) {
            Ok(ast) => scan_dom_access(rel, &raw, &ast, &mut out),
            Err(e) => out.push(Violation::new(rel, 0, "", format!("unparseable: {e}"))),
        }
        scanned += 1;
    }
    assert!(scanned > 20, "web DOM access scan found only {scanned} files");
    for &(p, ..) in ALLOWED_READS {
        if !idx.tracked.iter().any(|r| r == p || (p.ends_with('/') && r.starts_with(p))) {
            out.push(Violation::new(p, 0, "", "stale ALLOWED_READS entry: the path is gone"));
        }
    }
    out
}

//! Mechanical `syn` AST guard enforcing `[INV:gpu-context-loss-drop-order]`:
//!
//! 1. `SurfaceWindow` (`packages/backends/skia-desktop/src/host/multi_window.rs`) declares `presenter` and
//!    `a11y_adapter` strictly before `window` so GPU swapchains and AccessKit adapters always drop
//!    while the OS window handle is still alive.
//! 2. `GaneshPresenter` (`packages/backends/skia/src/gpu/ganesh.rs`) declares `renderer` strictly
//!    before `inner` and its `Drop` impl calls `evict_gpu_caches`.
//! 3. `MetalNativeSwapchain`, `D3D12NativeSwapchain`, and `VulkanNativeSwapchain` declare Skia
//!    surfaces before `direct_context` and `direct_context` before native device/queue/window
//!    owners, wrap `Offscreen { surface: Option<...> }`, and track `context_lost: bool` across all
//!    three Vulkan structs (`VulkanNativeSwapchain`, `VulkanWindowState`, `VulkanDeviceOwner`).
//! 4. `DesktopSession::from_parts` (`packages/backends/skia-desktop/src/session/mod.rs`) NEVER eagerly
//!    allocates a hardware offscreen `GpuSurface::new` (single `DirectContext` per hardware window).

use syn::visit::Visit;

use crate::{line_at, RepoIndex, Violation};

const MULTI_WINDOW_PATH: &str = "packages/backends/skia-desktop/src/host/multi_window.rs";
const SESSION_PATH: &str = "packages/backends/skia-desktop/src/session/mod.rs";
const GANESH_PATH: &str = "packages/backends/skia/src/gpu/ganesh.rs";
const METAL_PATH: &str = "packages/backends/skia/src/gpu/metal/mod.rs";
const D3D12_PATH: &str = "packages/backends/skia/src/gpu/d3d12/mod.rs";
const VULKAN_PATH: &str = "packages/backends/skia/src/gpu/vulkan/mod.rs";
const VULKAN_GUARDS_PATH: &str = "packages/backends/skia/src/gpu/vulkan/guards.rs";

fn collect_structs<'a>(items: &'a [syn::Item], out: &mut Vec<&'a syn::ItemStruct>) {
    for item in items {
        match item {
            syn::Item::Struct(s) => out.push(s),
            syn::Item::Mod(m) => {
                if let Some((_, inner)) = &m.content {
                    collect_structs(inner, out);
                }
            }
            _ => {}
        }
    }
}

fn collect_enums<'a>(items: &'a [syn::Item], out: &mut Vec<&'a syn::ItemEnum>) {
    for item in items {
        match item {
            syn::Item::Enum(e) => out.push(e),
            syn::Item::Mod(m) => {
                if let Some((_, inner)) = &m.content {
                    collect_enums(inner, out);
                }
            }
            _ => {}
        }
    }
}

fn collect_impls<'a>(items: &'a [syn::Item], out: &mut Vec<&'a syn::ItemImpl>) {
    for item in items {
        match item {
            syn::Item::Impl(imp) => out.push(imp),
            syn::Item::Mod(m) => {
                if let Some((_, inner)) = &m.content {
                    collect_impls(inner, out);
                }
            }
            _ => {}
        }
    }
}

fn field_positions(s: &syn::ItemStruct) -> Vec<(String, usize, usize)> {
    let syn::Fields::Named(named) = &s.fields else {
        return Vec::new();
    };
    named
        .named
        .iter()
        .enumerate()
        .filter_map(|(idx, f)| {
            let ident = f.ident.as_ref()?;
            Some((ident.to_string(), idx, ident.span().start().line))
        })
        .collect()
}

fn check_struct_field_order(
    rel: &str,
    raw: &str,
    ast: &syn::File,
    struct_name: &str,
    ordered_pairs: &[(&str, &str)],
    required_fields: &[&str],
    out: &mut Vec<Violation>,
) {
    let mut structs = Vec::new();
    collect_structs(&ast.items, &mut structs);
    let Some(s) = structs.into_iter().find(|s| s.ident == struct_name) else {
        out.push(Violation::new(
            rel,
            1,
            "",
            format!("missing struct `{struct_name}` ([INV:gpu-context-loss-drop-order])"),
        ));
        return;
    };
    let positions = field_positions(s);
    let find_pos = |name: &str| {
        positions
            .iter()
            .find(|(n, _, _)| n == name)
            .map(|(_, idx, ln)| (*idx, *ln))
    };

    for &req in required_fields {
        if find_pos(req).is_none() {
            let ln = s.ident.span().start().line;
            out.push(Violation::new(
                rel,
                ln,
                line_at(raw, ln),
                format!(
                    "`{struct_name}` must declare field `{req}` ([INV:gpu-context-loss-drop-order])"
                ),
            ));
        }
    }

    for &(before, after) in ordered_pairs {
        let Some((idx_before, ln_before)) = find_pos(before) else {
            let ln = s.ident.span().start().line;
            out.push(Violation::new(
                rel,
                ln,
                line_at(raw, ln),
                format!(
                    "`{struct_name}` missing field `{before}` required before `{after}` ([INV:gpu-context-loss-drop-order])"
                ),
            ));
            continue;
        };
        let Some((idx_after, _)) = find_pos(after) else {
            let ln = s.ident.span().start().line;
            out.push(Violation::new(
                rel,
                ln,
                line_at(raw, ln),
                format!(
                    "`{struct_name}` missing field `{after}` required after `{before}` ([INV:gpu-context-loss-drop-order])"
                ),
            ));
            continue;
        };
        if idx_before >= idx_after {
            out.push(Violation::new(
                rel,
                ln_before,
                line_at(raw, ln_before),
                format!(
                    "`{struct_name}` must declare `{before}` strictly BEFORE `{after}` for safe GPU teardown drop order ([INV:gpu-context-loss-drop-order])"
                ),
            ));
        }
    }
}

fn check_offscreen_surface_is_option(
    rel: &str,
    raw: &str,
    ast: &syn::File,
    enum_name: &str,
    out: &mut Vec<Violation>,
) {
    let mut enums = Vec::new();
    collect_enums(&ast.items, &mut enums);
    let Some(e) = enums.into_iter().find(|e| e.ident == enum_name) else {
        out.push(Violation::new(
            rel,
            1,
            "",
            format!("missing enum `{enum_name}` ([INV:gpu-context-loss-drop-order])"),
        ));
        return;
    };
    let Some(var) = e.variants.iter().find(|v| v.ident == "Offscreen") else {
        let ln = e.ident.span().start().line;
        out.push(Violation::new(
            rel,
            ln,
            line_at(raw, ln),
            format!("`{enum_name}` missing `Offscreen` variant ([INV:gpu-context-loss-drop-order])"),
        ));
        return;
    };
    let syn::Fields::Named(named) = &var.fields else {
        let ln = var.ident.span().start().line;
        out.push(Violation::new(
            rel,
            ln,
            line_at(raw, ln),
            format!("`{enum_name}::Offscreen` must wrap `surface: Option<Surface>` ([INV:gpu-context-loss-drop-order])"),
        ));
        return;
    };
    let Some(field) = named
        .named
        .iter()
        .find(|f| f.ident.as_ref().is_some_and(|i| i == "surface"))
    else {
        let ln = var.ident.span().start().line;
        out.push(Violation::new(
            rel,
            ln,
            line_at(raw, ln),
            format!("`{enum_name}::Offscreen` missing `surface` field ([INV:gpu-context-loss-drop-order])"),
        ));
        return;
    };
    let is_option = matches!(
        &field.ty,
        syn::Type::Path(tp) if tp.path.segments.last().is_some_and(|s| s.ident == "Option")
    );
    if !is_option {
        let ln = var.ident.span().start().line;
        out.push(Violation::new(
            rel,
            ln,
            line_at(raw, ln),
            format!("`{enum_name}::Offscreen::surface` must be `Option<Surface>` so Drop can release it before DirectContext abandon ([INV:gpu-context-loss-drop-order])"),
        ));
    }
}

fn block_mentions_method(block: &syn::Block, method: &str) -> bool {
    struct MethodFinder<'a> {
        method: &'a str,
        found: bool,
    }
    impl<'ast> Visit<'ast> for MethodFinder<'_> {
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            if call.method == self.method {
                self.found = true;
            }
            syn::visit::visit_expr_method_call(self, call);
        }
    }
    let mut f = MethodFinder { method, found: false };
    f.visit_block(block);
    f.found
}

fn block_calls_path(block: &syn::Block, a: &str, b: &str) -> Option<usize> {
    struct PathCallFinder<'a> {
        a: &'a str,
        b: &'a str,
        hit: Option<usize>,
    }
    impl<'ast> Visit<'ast> for PathCallFinder<'_> {
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let syn::Expr::Path(ep) = &*call.func {
                let segs: Vec<String> =
                    ep.path.segments.iter().map(|s| s.ident.to_string()).collect();
                if segs.len() >= 2
                    && segs[segs.len() - 2] == self.a
                    && segs[segs.len() - 1] == self.b
                {
                    let ln = ep
                        .path
                        .segments
                        .last()
                        .map_or(1, |s| s.ident.span().start().line);
                    self.hit = Some(ln);
                }
            }
            syn::visit::visit_expr_call(self, call);
        }
    }
    let mut f = PathCallFinder { a, b, hit: None };
    f.visit_block(block);
    f.hit
}

fn impl_type_name(imp: &syn::ItemImpl) -> String {
    match &*imp.self_ty {
        syn::Type::Path(p) => p
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn impl_trait_name(imp: &syn::ItemImpl) -> Option<String> {
    imp.trait_
        .as_ref()
        .and_then(|(_, path, _)| path.segments.last().map(|s| s.ident.to_string()))
}

pub fn scan_surface_window_drop_order(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    check_struct_field_order(
        rel,
        raw,
        ast,
        "SurfaceWindow",
        &[
            ("presenter", "window"),
            ("a11y_adapter", "window"),
            ("vsync_pacer", "window"),
        ],
        &["presenter", "a11y_adapter", "vsync_pacer", "window"],
        out,
    );
}

pub fn scan_ganesh_presenter_drop_order(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    check_struct_field_order(
        rel,
        raw,
        ast,
        "GaneshPresenter",
        &[("renderer", "inner")],
        &["renderer", "inner"],
        out,
    );
    let mut impls = Vec::new();
    collect_impls(&ast.items, &mut impls);
    let has_evict_drop = impls.iter().any(|imp| {
        impl_type_name(imp) == "GaneshPresenter"
            && impl_trait_name(imp).as_deref() == Some("Drop")
            && imp.items.iter().any(|item| match item {
                syn::ImplItem::Fn(f) if f.sig.ident == "drop" => {
                    block_mentions_method(&f.block, "evict_gpu_caches")
                }
                _ => false,
            })
    });
    if !has_evict_drop {
        out.push(Violation::new(
            rel,
            1,
            "",
            "`GaneshPresenter::drop` must call `evict_gpu_caches()` before dropping the native swapchain ([INV:gpu-context-loss-drop-order])",
        ));
    }
}

pub fn scan_desktop_session_lazy_gpu(rel: &str, raw: &str, ast: &syn::File, out: &mut Vec<Violation>) {
    let mut impls = Vec::new();
    collect_impls(&ast.items, &mut impls);
    let mut found_from_parts = false;
    for imp in impls {
        if impl_type_name(imp) != "DesktopSession" || imp.trait_.is_some() {
            continue;
        }
        for item in &imp.items {
            if let syn::ImplItem::Fn(f) = item
                && f.sig.ident == "from_parts"
            {
                found_from_parts = true;
                if let Some(ln) = block_calls_path(&f.block, "GpuSurface", "new") {
                    out.push(Violation::new(
                        rel,
                        ln,
                        line_at(raw, ln),
                        "`DesktopSession::from_parts` must NOT eagerly call `GpuSurface::new` (single DirectContext per hardware window [INV:gpu-context-loss-drop-order])",
                    ));
                }
            }
        }
    }
    if !found_from_parts {
        out.push(Violation::new(
            rel,
            1,
            "",
            "missing `DesktopSession::from_parts` ([INV:gpu-context-loss-drop-order])",
        ));
    }
}

pub fn check_gpu_context_loss_drop_order(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();

    if let Some(p) = idx.parse_rust(MULTI_WINDOW_PATH) {
        scan_surface_window_drop_order(MULTI_WINDOW_PATH, &p.raw, &p.ast, &mut violations);
    } else {
        violations.push(Violation::new(MULTI_WINDOW_PATH, 1, "", "missing multi_window.rs"));
    }

    if let Some(p) = idx.parse_rust(SESSION_PATH) {
        scan_desktop_session_lazy_gpu(SESSION_PATH, &p.raw, &p.ast, &mut violations);
    } else {
        violations.push(Violation::new(SESSION_PATH, 1, "", "missing session.rs"));
    }

    if let Some(p) = idx.parse_rust(GANESH_PATH) {
        scan_ganesh_presenter_drop_order(GANESH_PATH, &p.raw, &p.ast, &mut violations);
    } else {
        violations.push(Violation::new(GANESH_PATH, 1, "", "missing ganesh.rs"));
    }

    if let Some(p) = idx.parse_rust(METAL_PATH) {
        check_struct_field_order(
            METAL_PATH,
            &p.raw,
            &p.ast,
            "MetalNativeSwapchain",
            &[
                ("target", "direct_context"),
                ("direct_context", "command_queue"),
                ("direct_context", "_device"),
            ],
            &["context_lost"],
            &mut violations,
        );
        check_offscreen_surface_is_option(METAL_PATH, &p.raw, &p.ast, "MetalTarget", &mut violations);
    } else {
        violations.push(Violation::new(METAL_PATH, 1, "", "missing metal/mod.rs"));
    }

    if let Some(p) = idx.parse_rust(D3D12_PATH) {
        check_struct_field_order(
            D3D12_PATH,
            &p.raw,
            &p.ast,
            "D3D12NativeSwapchain",
            &[
                ("target", "direct_context"),
                ("direct_context", "_backend_context"),
            ],
            &["context_lost"],
            &mut violations,
        );
        check_offscreen_surface_is_option(D3D12_PATH, &p.raw, &p.ast, "D3D12Target", &mut violations);
    } else {
        violations.push(Violation::new(D3D12_PATH, 1, "", "missing d3d12/mod.rs"));
    }

    if let Some(p) = idx.parse_rust(VULKAN_PATH) {
        check_struct_field_order(
            VULKAN_PATH,
            &p.raw,
            &p.ast,
            "VulkanNativeSwapchain",
            &[
                ("surface", "direct_context"),
                ("direct_context", "window"),
                ("window", "owner"),
            ],
            &["context_lost"],
            &mut violations,
        );
    } else {
        violations.push(Violation::new(VULKAN_PATH, 1, "", "missing vulkan/mod.rs"));
    }

    if let Some(p) = idx.parse_rust(VULKAN_GUARDS_PATH) {
        check_struct_field_order(
            VULKAN_GUARDS_PATH,
            &p.raw,
            &p.ast,
            "VulkanWindowState",
            &[],
            &["context_lost"],
            &mut violations,
        );
        check_struct_field_order(
            VULKAN_GUARDS_PATH,
            &p.raw,
            &p.ast,
            "VulkanDeviceOwner",
            &[],
            &["context_lost"],
            &mut violations,
        );
    } else {
        violations.push(Violation::new(VULKAN_GUARDS_PATH, 1, "", "missing vulkan/guards.rs"));
    }

    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_window_before_presenter_and_eager_gpu_surface() {
        let bad_win = r#"
            pub struct SurfaceWindow<A> {
                pub window: Arc<Window>,
                pub presenter: WindowPresenter,
                pub a11y_adapter: AccessKitAdapter,
                pub vsync_pacer: Option<WindowVsyncPacer>,
            }
        "#;
        let ast = syn::parse_file(bad_win).unwrap();
        let mut out = Vec::new();
        scan_surface_window_drop_order(MULTI_WINDOW_PATH, bad_win, &ast, &mut out);
        assert_eq!(out.len(), 3, "expected presenter, a11y_adapter & vsync_pacer order violations: {out:?}");

        let bad_session = r#"
            impl<A> DesktopSession<A> {
                pub fn from_parts() {
                    let _ = GpuSurface::new(Default::default());
                }
            }
        "#;
        let ast = syn::parse_file(bad_session).unwrap();
        let mut out = Vec::new();
        scan_desktop_session_lazy_gpu(SESSION_PATH, bad_session, &ast, &mut out);
        assert_eq!(out.len(), 1, "expected eager GpuSurface::new violation: {out:?}");
    }

    #[test]
    fn accepts_safe_drop_order_and_lazy_session() {
        let good_win = r#"
            pub struct SurfaceWindow<A> {
                pub presenter: WindowPresenter,
                pub a11y_adapter: AccessKitAdapter,
                pub vsync_pacer: Option<WindowVsyncPacer>,
                pub window: Arc<Window>,
            }
        "#;
        let ast = syn::parse_file(good_win).unwrap();
        let mut out = Vec::new();
        scan_surface_window_drop_order(MULTI_WINDOW_PATH, good_win, &ast, &mut out);
        assert!(out.is_empty(), "{out:?}");

        let good_session = r#"
            impl<A> DesktopSession<A> {
                pub fn from_parts() {
                    let gpu_surface: Option<()> = None;
                }
            }
        "#;
        let ast = syn::parse_file(good_session).unwrap();
        let mut out = Vec::new();
        scan_desktop_session_lazy_gpu(SESSION_PATH, good_session, &ast, &mut out);
        assert!(out.is_empty(), "{out:?}");
    }
}

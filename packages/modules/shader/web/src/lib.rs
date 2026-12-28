//! Web DOM, WebGL2/Canvas2D, and SSR adapter (`WebTableSystem`) for `nativeview-shader` (`nv.shader`).

#![warn(missing_docs)]

#[cfg(target_arch = "wasm32")]
mod gl_context;
#[cfg(any(target_arch = "wasm32", test))]
mod params;
#[cfg(target_arch = "wasm32")]
mod watcher;
#[cfg(target_arch = "wasm32")]
mod webgl;

use core::fmt::Write as _;
#[cfg(target_arch = "wasm32")]
use core::sync::atomic::{AtomicU64, Ordering};

use nativeview_backend_web::table_system::css_lock::{
    format_usize_ascii, push_replaced_inset_size_rule,
};
#[cfg(any(target_arch = "wasm32", test))]
use nativeview_backend_web::table_system::css_lock::LiveInlineCss;
use nativeview_backend_web::{
    MemoryPressureLevel, ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableSystem,
};
use nativeview_shader::{Shader, ShaderUniforms};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::Layout;

#[cfg(target_arch = "wasm32")]
static NEXT_SYSTEM_ID: AtomicU64 = AtomicU64::new(1);

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) const MAX_BACKING_DIM: u32 = 4096;

#[cfg(any(target_arch = "wasm32", test))]
thread_local! {
    pub(crate) static SHADER_LOCKS: LiveInlineCss = LiveInlineCss::new();
}

/// `WebTableSystem` plugin for [`Shader`] (`nv.shader`).
#[derive(Debug, Clone)]
pub struct ShaderWebSystem {
    #[cfg(target_arch = "wasm32")]
    system_id: u64,
}

impl Default for ShaderWebSystem {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl ShaderWebSystem {
    /// Creates a new Web shader plugin instance.
    #[inline]
    pub fn new() -> Self {
        Self {
            #[cfg(target_arch = "wasm32")]
            system_id: NEXT_SYSTEM_ID.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// Returns the currently active shared offscreen WebGL2 `<canvas>` backing
    /// `ShaderWebSystem`, or `None` when idle or when WebGL2 is unavailable.
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn shared_webgl_canvas() -> Option<web_sys::HtmlCanvasElement> {
        webgl::shared_webgl_canvas()
    }

    /// Returns the currently active shared `WebGl2RenderingContext` backing
    /// `ShaderWebSystem`, or `None` when idle or when WebGL2 is unavailable.
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn shared_webgl_context() -> Option<web_sys::WebGl2RenderingContext> {
        webgl::shared_webgl_context()
    }
}

impl WebTableSystem for ShaderWebSystem {
    fn slot(&self) -> TableSlot {
        Shader::slot()
    }

    fn priority(&self) -> u8 {
        112
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG
            | WebTableCaps::STYLE
            | WebTableCaps::INLINE_CSS
            | WebTableCaps::SSR_ATTRS
            | WebTableCaps::REMOVE_NODE
    }

    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("canvas")
    }

    fn watched_slots(&self) -> TableSet {
        TableSet(Layout::slot().bit())
    }

    fn write_inline_css(&self, _store: &NodeStore, _node: NodeId, _out: &mut String) {
        #[cfg(target_arch = "wasm32")]
        SHADER_LOCKS.with(|l| l.write_css(self.system_id, _node, _out));
    }

    fn resolve_style(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut ResolvedNodeStyle,
    ) {
        let Some(row) = store.try_row::<Shader>(node) else {
            return;
        };
        push_replaced_inset_size_rule(store, node, out);
        let mut decls = String::with_capacity(128);
        if row.preset().is_builtin() {
            let uniforms = store.resource::<ShaderUniforms>(row.uniforms());
            decls.push_str("background:");
            row.preset().write_css_fallback(uniforms, &mut decls);
            decls.push(';');
        }
        if row.shader_flags().clip_to_bounds() {
            decls.push_str("overflow:hidden;");
        }
        if !decls.is_empty() {
            out.push_hashed_class_rule("nv-shader-", decls);
        }
    }

    fn write_ssr_attrs(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(row) = store.try_row::<Shader>(node) else {
            return;
        };
        let preset = row.preset();
        let mode = if preset.is_builtin() {
            "preset"
        } else {
            "custom"
        };
        let _ = write!(
            out,
            " data-nv-shader=\"{mode}\" data-nv-shader-preset=\"{}\"",
            preset.as_str()
        );
        let flags = row.shader_flags();
        if flags.is_running() {
            out.push_str(" data-nv-shader-animate=\"true\"");
        }
        if flags.paused() {
            out.push_str(" data-nv-shader-paused=\"true\"");
        }
        let ucount = store
            .resource::<ShaderUniforms>(row.uniforms())
            .map_or(0, |u| u.len());
        if ucount > 0 {
            let _ = write!(out, " data-nv-shader-uniforms=\"{ucount}\"");
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Shader>(node) else {
            ctx.remove_attr(node, "data-nv-shader");
            ctx.remove_attr(node, "data-nv-shader-preset");
            ctx.remove_attr(node, "data-nv-shader-animate");
            ctx.remove_attr(node, "data-nv-shader-paused");
            ctx.remove_attr(node, "data-nv-shader-uniforms");
            return;
        };
        let preset = row.preset();
        ctx.set_attr(
            node,
            "data-nv-shader",
            if preset.is_builtin() {
                "preset"
            } else {
                "custom"
            },
        );
        ctx.set_attr(node, "data-nv-shader-preset", preset.as_str());

        let flags = row.shader_flags();
        if flags.is_running() {
            ctx.set_attr(node, "data-nv-shader-animate", "true");
        } else {
            ctx.remove_attr(node, "data-nv-shader-animate");
        }
        if flags.paused() {
            ctx.set_attr(node, "data-nv-shader-paused", "true");
        } else {
            ctx.remove_attr(node, "data-nv-shader-paused");
        }

        let ucount = store
            .resource::<ShaderUniforms>(row.uniforms())
            .map_or(0, |u| u.len());
        if ucount > 0 {
            let mut buf = [0u8; 20];
            ctx.set_attr(
                node,
                "data-nv-shader-uniforms",
                format_usize_ascii(ucount, &mut buf),
            );
        } else {
            ctx.remove_attr(node, "data-nv-shader-uniforms");
        }

        ctx.request_connected_sync(node);
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, _node: NodeId) {
        #[cfg(target_arch = "wasm32")]
        webgl::remove_node(self.system_id, _node);
    }

    fn reset(&self) {
        #[cfg(target_arch = "wasm32")]
        webgl::clear_system(self.system_id);
    }

    fn trim_memory(&self, _level: MemoryPressureLevel) {
        #[cfg(target_arch = "wasm32")]
        webgl::trim_memory(_level);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, _tag: &str, el: &web_sys::Element) {
        webgl::render_shader_dom(self.system_id, el, store, node);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        webgl::render_shader_dom(self.system_id, el, store, node);
    }
}

#[cfg(test)]
mod tests;

//! A surface's live semantic color palettes (`:root` / `[data-nv-theme]` custom properties) as one
//! sheet whose whole text is replaced on every change.
//!
//! Palettes are latest-wins state. The shared cascade ([`super::cascade`]) is append-only and
//! inserts each rule text once per document, so a palette returning to an earlier value
//! (`Light -> Dark -> Light`) would be skipped there as already seen and the stale `Dark` rule,
//! inserted later, would keep winning.

use js_sys::Array;
use wasm_bindgen::JsCast;

use super::cascade::{create_style_el, nv_adopt_sheets, style_parent};
use super::wasm::{document_host, nv_remove};

/// The surface-owned palette sheet: an adopted constructable sheet, else a `<style
/// data-nv-tier="palette">`. Removed from the document on drop (surface teardown).
pub(crate) enum PaletteSheet {
    Adopted { doc: web_sys::Document, sheet: web_sys::CssStyleSheet },
    Style(web_sys::Element),
}

impl PaletteSheet {
    /// Mounts an empty palette sheet after the cascade sheets (same `@layer nv-base`, so it
    /// overrides the SSR base palette in `<style data-nv-ssr>`).
    pub(crate) fn mount(doc: &web_sys::Document) -> Option<Self> {
        if let Ok(sheet) = web_sys::CssStyleSheet::new()
            && nv_adopt_sheets(doc, &Array::of1(&sheet))
        {
            return Some(Self::Adopted { doc: doc.clone(), sheet });
        }
        let el = create_style_el(doc, &document_host(doc))?;
        let _ = el.set_attribute("data-nv-tier", "palette");
        style_parent(doc)?.append_child(&el).ok()?;
        Some(Self::Style(el))
    }

    /// Replaces the sheet's whole text with `css`.
    pub(crate) fn replace(&self, css: &str) {
        match self {
            Self::Adopted { sheet, .. } => {
                let _ = sheet.replace_sync(css);
            }
            Self::Style(el) => el.set_text_content(Some(css)),
        }
    }
}

impl Drop for PaletteSheet {
    fn drop(&mut self) {
        match self {
            Self::Adopted { doc, sheet } => {
                if let Ok(list) = js_sys::Reflect::get(doc, &"adoptedStyleSheets".into()) {
                    nv_remove(list.unchecked_ref::<Array>(), sheet);
                }
            }
            Self::Style(el) => el.remove(),
        }
    }
}

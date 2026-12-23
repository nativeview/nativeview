//! Automatic islands partitioning for static prose and playground docs pages.
//!
//! Pure prose docs pages (e.g. `/docs/getting-started/quickstart/` and all non-playground MDX
//! pages) ship static HTML + CSS + the universal `< 3 KiB` island bootstrapper + a tiny `< 3 KiB`
//! zero-WASM interactive chrome script (theme toggle, copy-code, copy-markdown, sidebar/mobile
//! nav, and on-demand Search hydration). Zero `nativeview_docs_site.wasm` bytes are downloaded on
//! cold load; embedded interactive playgrounds lazy-load WASM/JS only when visible or interacted.

use nativeview_mdx::{API_MANIFEST_FILE_NAME, Block, CompiledPage};
use nativeview_web_delivery::boot_plan::{IslandBootstrapOptions, render_island_bootstrap_script};
use nativeview_web_delivery::manifest::{AssetManifest, resolve_asset_url};

/// Returns `true` when `page` declares an interactive stage (`frontmatter.stage`) or embeds an
/// interactive playground component (`<LiveDemo>`, `<ModuleBento>`, `<Playground>`).
pub(crate) fn page_has_interactive_playground(page: &CompiledPage) -> bool {
    if nativeview_docs::primitives::page_stage(page).is_some() {
        return true;
    }
    blocks_have_playground(&page.blocks)
}

fn blocks_have_playground(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match block {
        Block::Component { name, children, .. } => {
            matches!(name.as_str(), "LiveDemo" | "ModuleBento" | "Playground")
                || blocks_have_playground(children)
        }
        Block::Directive { children, .. } | Block::Blockquote(children) => {
            blocks_have_playground(children)
        }
        _ => false,
    })
}

fn escape_js_str(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// Emits the tiny universal island bootstrapper + zero-WASM docs chrome islands (theme toggle,
/// copy-code, copy-markdown, sidebar/mobile nav) + on-demand lazy hydration for Search (`⌘K`)
/// and embedded playgrounds (`nv:island-hydrated`).
pub(crate) fn docs_prose_islands_body_scripts(
    base_path: &str,
    wasm_manifest: Option<&AssetManifest>,
    encoded_island_srcs: &str,
    include_api_index: bool,
    auto_hydrate_playgrounds: bool,
) -> String {
    let boot = render_island_bootstrap_script(&IslandBootstrapOptions::default());
    let storage_key = escape_js_str(nativeview_docs_site::THEME_MODE_STORAGE_KEY);
    let escaped_base = escape_js_str(base_path);
    let escaped_srcs = escape_js_str(encoded_island_srcs);

    let (entry_js, has_wasm, fb_shim, fb_shim_sri, fb_app, fb_app_sri) = match wasm_manifest {
        Some(m) => {
            let entry = escape_js_str(&m.entry_url(base_path));
            let has_w = m.wasm.is_some();
            let (s, si, a, ai) = match &m.js_fallback {
                Some(fb) => (
                    escape_js_str(&resolve_asset_url(base_path, &fb.shim.path)),
                    escape_js_str(fb.shim.integrity.as_deref().unwrap_or("")),
                    escape_js_str(&resolve_asset_url(base_path, &fb.app.path)),
                    escape_js_str(fb.app.integrity.as_deref().unwrap_or("")),
                ),
                None => (String::new(), String::new(), String::new(), String::new()),
            };
            (entry, has_w, s, si, a, ai)
        }
        None => (
            String::new(),
            false,
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ),
    };
    let api_url = if include_api_index {
        escape_js_str(&resolve_asset_url(base_path, API_MANIFEST_FILE_NAME))
    } else {
        String::new()
    };

    format!(
        r#"{boot}
<script type="module" data-nv-docs-islands>
(()=>{{
const d=document,de=d.documentElement,KEY="{storage_key}";
const mqD=matchMedia?.("(prefers-color-scheme: dark)"),mqH=matchMedia?.("(prefers-contrast: more)");
const curMode=()=>{{try{{const m=localStorage.getItem(KEY);return m==="light"||m==="dark"?m:"system"}}catch{{return"system"}}}};
const resolve=m=>((m==="light"||m==="dark")?m:(mqD?.matches?"dark":"light"))+(mqH?.matches?"-hc":"");
const applyMode=m=>{{
  try{{if(m==="system")localStorage.removeItem(KEY);else localStorage.setItem(KEY,m)}}catch{{}}
  if(m==="system")de.removeAttribute("data-theme-mode");else de.setAttribute("data-theme-mode",m);
  const tok=resolve(m);
  de.setAttribute("data-nv-appearance",tok);
  de.setAttribute("data-theme",tok.startsWith("light")?"light":"dark");
  for(const k of["system","light","dark"]){{const b=d.querySelector('[data-testid="docs-theme-mode-option-'+k+'"]');if(b)b.setAttribute("aria-checked",k===m?"true":"false")}}
}};
const toggleTheme=()=>{{const dark=!(de.getAttribute("data-nv-appearance")||"dark").startsWith("light");applyMode(dark?"light":"dark")}};
let hydP=null;
const loadSc=(src,sri)=>new Promise((res,rej)=>{{const s=d.createElement("script");s.src=src;if(sri){{s.integrity=sri;s.crossOrigin="anonymous"}}s.onload=res;s.onerror=rej;d.head.appendChild(s)}});
const hydrateOnDemand=()=>{{
  if(window.__NV_DOCS__)return Promise.resolve(window.__NV_DOCS__);
  if(hydP)return hydP;
  const entry="{entry_js}",hasW={has_wasm},shim="{fb_shim}",shimSri="{fb_shim_sri}",app="{fb_app}",appSri="{fb_app_sri}",apiUrl="{api_url}";
  if(!entry&&!app)return Promise.resolve(null);
  hydP=(async()=>{{
    try{{
      const apiP=apiUrl?fetch(apiUrl).then(r=>r.ok?r.arrayBuffer():null).then(b=>b?new Uint8Array(b):undefined).catch(()=>undefined):Promise.resolve(undefined);
      let fn,eng;
      if(hasW&&typeof WebAssembly==="object"){{const m=await import(entry);await m.default();fn=m.hydrate_docs_app;eng="wasm"}}
      else if(app){{await loadSc(shim,shimSri);await loadSc(app,appSri);fn=globalThis.__rt.initWbg().hydrate_docs_app;eng="js"}}
      else return null;
      const c=fn("app","{escaped_base}","{escaped_srcs}",await apiP);
      window.__NV_DOCS__=c;
      window.dispatchEvent(new CustomEvent("nv:docs-hydrated",{{detail:{{engine:eng,adopted:c.adopted_nodes,mismatches:c.mismatches}}}}));
      return c;
    }}catch(e){{console.error("[nv-docs] lazy hydration failed",e);hydP=null;return null}}
  }})();
  return hydP;
}};
window.__NV_HYDRATE_DOCS__=hydrateOnDemand;
const copyText=async(btn,text)=>{{
  if(!text)return;
  try{{await navigator.clipboard?.writeText(text)}}catch{{}}
  const prev=btn.getAttribute("aria-label")||"";
  btn.setAttribute("data-nv-copied","true");btn.setAttribute("aria-label","Copied");
  setTimeout(()=>{{btn.removeAttribute("data-nv-copied");if(prev)btn.setAttribute("aria-label",prev)}},1800);
}};
const wire=()=>{{
  d.addEventListener("click",async e=>{{
    if(window.__NV_DOCS__)return;
    const t=e.target?.closest?.('[data-testid]');if(!t)return;
    const id=t.getAttribute("data-testid")||"";
    if(id==="docs-theme-toggle"||id==="docs-workbench-toggle"){{e.preventDefault();toggleTheme();return}}
    if(id.startsWith("docs-theme-mode-option-")){{e.preventDefault();applyMode(id.slice(23));return}}
    if(id==="docs-sidebar-toggle"||id==="docs-mobile-menu-toggle"){{
      e.preventDefault();
      const sb=d.querySelector('[data-testid="docs-sidebar-desktop"]');
      if(sb){{const h=sb.hasAttribute("hidden");if(h)sb.removeAttribute("hidden");else sb.setAttribute("hidden","");t.setAttribute("aria-expanded",String(h))}}
      return;
    }}
    if(id==="docs-copy-markdown"){{
      e.preventDefault();
      const alt=d.querySelector('link[rel="alternate"][type="text/markdown"]');
      if(alt?.href){{try{{const r=await fetch(alt.href);if(r.ok)await copyText(t,await r.text())}}catch{{}}}}
      return;
    }}
    if(id.endsWith("-copy")||t.getAttribute("aria-label")==="Copy code"){{
      e.preventDefault();
      const box=t.closest('[data-testid^="docs-code-"]')||t.parentElement?.parentElement;
      const pre=box?.querySelector("pre,code");
      if(pre)await copyText(t,pre.textContent||"");
      return;
    }}
    if(id==="docs-search-trigger"){{
      e.preventDefault();
      const c=await hydrateOnDemand();
      if(c)d.querySelector('[data-testid="docs-search-trigger"]')?.click();
    }}
  }},true);
  d.addEventListener("keydown",async e=>{{
    if(window.__NV_DOCS__)return;
    if((e.metaKey||e.ctrlKey)&&e.key.toLowerCase()==="k"){{
      e.preventDefault();
      const c=await hydrateOnDemand();
      if(c)d.querySelector('[data-testid="docs-search-trigger"]')?.click();
    }}
  }});
  if({auto_hydrate_playgrounds}){{
    d.addEventListener("nv:island-hydrated",()=>{{if(!window.__NV_DOCS__)hydrateOnDemand()}});
  }}
  const onMq=()=>{{if(curMode()==="system")applyMode("system")}};
  mqD?.addEventListener?.("change",onMq);mqH?.addEventListener?.("change",onMq);
}};
d.readyState==="loading"?d.addEventListener("DOMContentLoaded",wire,{{once:true}}):wire();
}})();
</script>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_web_delivery::manifest::AssetRecord;

    #[test]
    fn prose_islands_script_embeds_tiny_loader_and_omits_eager_wasm_boot() {
        let manifest = AssetManifest::new(AssetRecord {
            path: "assets/nativeview_docs_site.abc123.js".into(),
            hash: "abc123".into(),
            raw_bytes: 10000,
            gz_bytes: None,
            br_bytes: None,
            integrity: None,
        });
        let html = docs_prose_islands_body_scripts("", Some(&manifest), "", false, false);
        assert!(html.contains("data-nv-island-boot"));
        assert!(html.contains("data-nv-docs-islands"));
        assert!(html.contains("docs-theme-toggle"));
        assert!(html.contains("docs-copy-markdown"));
        assert!(html.contains("docs-sidebar-toggle"));
        assert!(html.contains("docs-search-trigger"));
        assert!(html.contains("window.__NV_HYDRATE_DOCS__"));
        assert!(
            html.len() < 8192,
            "combined island boot + docs chrome must stay compact (< 8 KiB raw), got {}",
            html.len()
        );
    }
}

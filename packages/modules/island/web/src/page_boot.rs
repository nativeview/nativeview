//! Universal tiny (< 2.5 KiB minified, < 1.1 KiB brotli) island runtime bootstrapper.
//!
//! Observes the elements carrying [`attr::ISLAND`] via `IntersectionObserver` (`visible`),
//! `requestIdleCallback` (`idle`), or first `pointerdown`/`focusin`/`keydown` (`interaction`),
//! loads only the required island chunk via `document.__nvHost.loadChunk` (working with both
//! `wasm-split` and `rustc-codegen-js` dynamic ESM chunks) or `data-nv-src` / `data-nv-js-src`,
//! hydrates only that island's DOM subtree, and optionally prefetches same-origin static links
//! alongside CSS `@view-transition { navigation: auto }`.

use nativeview_backend_web::html::write_attr;
use nativeview_island::attr;

/// Configuration for [`render_island_bootstrap_script`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IslandBootstrapOptions {
    /// Optional CSP `nonce="..."` stamped onto the emitted `<script>` tag.
    script_nonce: Option<String>,
    /// When `true` (default), enables tiny hover/focus same-origin link prefetching (automatically
    /// skipped on `constrained` / `saveData` clients).
    enable_prefetch: bool,
}

impl Default for IslandBootstrapOptions {
    fn default() -> Self {
        Self {
            script_nonce: None,
            enable_prefetch: true,
        }
    }
}

impl IslandBootstrapOptions {
    /// Creates default options with hover/focus prefetching enabled and no CSP nonce.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets an optional CSP `nonce` attribute on the emitted `<script>` tag.
    #[must_use]
    pub fn with_script_nonce(mut self, nonce: impl Into<String>) -> Self {
        let raw = nonce.into();
        let trimmed = raw.trim();
        self.script_nonce = (!trimmed.is_empty() && !trimmed.contains(char::is_control))
            .then(|| trimmed.to_owned());
        self
    }

    /// Enables or disables lightweight same-origin link prefetching on hover/focus.
    #[must_use]
    pub const fn with_prefetch(mut self, enable: bool) -> Self {
        self.enable_prefetch = enable;
        self
    }
}

/// Minified universal island bootstrapper core (< 2.5 KiB raw, < 1.1 KiB brotli). `@island` and
/// `@event` stand for [`attr::ISLAND`] and [`attr::HYDRATED_EVENT`].
const ISLAND_BOOT_CORE_JS: &str = concat!(
    "const d=document,h=()=>(d.__nvHost??={}),I=()=>(h().islands??={}),M=()=>(h().modules??={}),",
    "G=(e,k)=>e.getAttribute(\"data-nv-\"+k)||\"\",S=(e,k,v)=>e.setAttribute(\"data-nv-\"+k,v),st=(s,v)=>S(s.el,\"island-state\",s.state=v);",
    "const V=\"visible\",N=\"interaction\",P={visible:[1,V],viewport:[1,V],idle:[2,\"idle\"],interaction:[3,N],interact:[3,N],event:[3,N],adaptive:[4,\"adaptive\"]};",
    "const w=(e,tr,go)=>{",
    "if(tr===4)tr=String(h().deviceTier||d.documentElement?.dataset?.nvTier||\"\").trim().toLowerCase()===\"constrained\"?3:0;",
    "if(tr===1&&\"IntersectionObserver\"in window){const io=new IntersectionObserver(es=>{if(es.some(x=>x.isIntersecting)){io.disconnect();go()}},{rootMargin:\"200px\"});io.observe(e);return()=>io.disconnect()}",
    "if(tr===2){const r=requestIdleCallback,t=r?r(go,{timeout:2e3}):setTimeout(go,200);return()=>(r?cancelIdleCallback(t):clearTimeout(t))}",
    "if(tr===3){const ev=[\"pointerdown\",\"focusin\",\"keydown\"],off=()=>ev.forEach(x=>e.removeEventListener(x,f,1)),f=()=>{off();go()};ev.forEach(x=>e.addEventListener(x,f,1));return off}",
    "let ok=1;queueMicrotask(()=>{if(ok)go()});return()=>{ok=0}};",
    "const run=(m,e,id,pr)=>m.hydrate_island?m.hydrate_island(e,id,pr):m.mount_island?.(G(e,\"app\"),id,G(e,\"config\"));",
    "const load=async s=>{",
    "const{el:e,id}=s,pr=G(e,\"props\"),ck=G(e,\"chunk\"),src=G(e,\"src\"),js=G(e,\"js-src\");",
    "S(e,\"hydrated\",\"true\");",
    "e.dispatchEvent(new CustomEvent(\"@event\",{bubbles:1,detail:{islandId:id,trigger:s.tn,props:pr}}));",
    "if(!ck&&!src&&!js)return st(s,\"mounted\");",
    "st(s,\"loading\");",
    "try{",
    "if(ck){const lc=h().loadChunk||h().loadWasmChunk;if(lc)await lc(ck);await h().hydrateIsland?.(e,id,pr)}",
    "else if(typeof WebAssembly===\"object\"&&src){const m=await import(src),mods=M();await(mods[src]??=Promise.resolve(m.default?.()).catch(x=>{delete mods[src];throw x}));s.ctrl=run(m,e,id,pr)}",
    "else if(js)s.ctrl=run(await import(js),e,id,pr);",
    "else return st(s,\"static\");",
    "st(s,\"mounted\")",
    "}catch(x){st(s,\"failed\");console.error(\"[nv] island \"+id,x)}};",
    "const boot=sc=>{const out=[],all=I();for(const e of(sc||d).querySelectorAll(\"[@island]\")){const id=G(e,\"island\");if(!id||all[id])continue;const[tr,tn]=P[G(e,\"hydrate\").trim().toLowerCase()]||[0,\"load\"];const s=all[id]={owner:0,el:e,id,tr,tn,state:\"pending\",ctrl:null,cancel:null};st(s,\"pending\");s.cancel=w(e,tr,()=>{s.cancel=null;load(s)});out.push(s)}return out};",
    "h().islandApi=Object.assign(h().islandApi||{},{boot,get:id=>I()[id]||null});",
    "d.readyState===\"loading\"?d.addEventListener(\"DOMContentLoaded\",()=>boot(),{once:1}):boot();"
);

/// Optional lightweight same-origin link prefetcher (< 300 B raw) for browsers without Speculation Rules.
const ISLAND_PREFETCH_JS: &str = concat!(
    "{const pf=new Set(),go=e=>{if(h().deviceTier===\"constrained\"||navigator.connection?.saveData)return;",
    "const a=e.target?.closest?.(\"a[href]\");if(!a||a.download||a.hasAttribute(\"data-nv-hard-nav\"))return;",
    "let u;try{u=new URL(a.href,location.href)}catch{return}",
    "if(u.origin!==location.origin||u.pathname+u.search===location.pathname+location.search||pf.has(u.href))return;",
    "pf.add(u.href);d.head.appendChild(Object.assign(d.createElement(\"link\"),{rel:\"prefetch\",href:u.href}))};",
    "[\"pointerenter\",\"focusin\"].forEach(x=>d.addEventListener(x,go,1))}"
);

/// Emits the self-contained `<script type="module">` (marked [`attr::BOOT_SCRIPT`]) universal island
/// bootstrapper (`< 2.4 KiB` raw, `< 1.1 KiB` brotli).
#[must_use]
pub fn render_island_bootstrap_script(opts: &IslandBootstrapOptions) -> String {
    let mut nonce = String::new();
    if let Some(n) = &opts.script_nonce {
        write_attr("nonce", n, &mut nonce);
    }
    let core = ISLAND_BOOT_CORE_JS
        .replace("@island", attr::ISLAND)
        .replace("@event", attr::HYDRATED_EVENT);
    let prefetch = if opts.enable_prefetch { ISLAND_PREFETCH_JS } else { "" };
    format!("<script type=\"module\" {boot}{nonce}>{core}{prefetch}</script>", boot = attr::BOOT_SCRIPT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn island_bootstrap_script_stays_under_3kib_and_supports_all_triggers_and_dual_engine() {
        let script = render_island_bootstrap_script(&IslandBootstrapOptions::default());
        assert!(script.starts_with("<script type=\"module\" data-nv-island-boot>"));
        assert!(script.ends_with("</script>"));
        assert!(
            script.len() < 3072,
            "island bootstrap script must stay < 3 KiB raw, got {} bytes",
            script.len()
        );
        for needle in [
            "IntersectionObserver",
            "requestIdleCallback",
            "pointerdown",
            "[data-nv-island]",
            "\"hydrate\"",
            "\"chunk\"",
            "\"src\"",
            "\"js-src\"",
            "\"props\"",
            "loadChunk",
            "loadWasmChunk",
            "typeof WebAssembly===\"object\"",
            "nv:island-hydrated",
            "rel:\"prefetch\"",
        ] {
            assert!(script.contains(needle), "missing {needle} in island bootstrap");
        }

        let no_prefetch =
            render_island_bootstrap_script(&IslandBootstrapOptions::new().with_prefetch(false));
        assert!(!no_prefetch.contains("rel:\"prefetch\""));

        let with_nonce =
            render_island_bootstrap_script(&IslandBootstrapOptions::new().with_script_nonce("abc123"));
        assert!(with_nonce.contains(" nonce=\"abc123\""));
        for unsafe_nonce in ["", "  ", "a\nb"] {
            let script = render_island_bootstrap_script(
                &IslandBootstrapOptions::new().with_script_nonce(unsafe_nonce),
            );
            assert!(!script.contains("nonce="), "{unsafe_nonce:?}");
        }
    }
}

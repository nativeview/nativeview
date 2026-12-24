//! Standalone SSR island bootstrapper (`standalone_island_boot_script`).
//!
//! Emits a self-contained `<script type="module">` that discovers the island elements carrying a
//! module source ([`attr::ISLAND`] and [`attr::SRC`]) and boots them directly, with zero parent
//! WASM runtime, sharing the exact `document.__nvHost.islands` registry and
//! `document.__nvHost.modules` cache used by `loader.rs`.
//!
//! Standalone-booted entries carry `owner: 0` so a parent WASM runtime that hydrates later can
//! adopt them in place (`nv_island_sync`) without tearing down or remounting.

use nativeview_backend_web::document_host::{MOUNT_ROOT_ATTR, MOUNT_ROOT_SCOPE_ATTR};
use nativeview_island::attr;

/// Returns a self-contained `<script type="module">` tag (marked [`attr::BOOT_SCRIPT`]) that boots
/// every SSR-rendered island element with a module source without waiting for any parent WASM
/// runtime, and exposes lifecycle controls on `document.__nvHost.islandApi`.
pub fn standalone_island_boot_script() -> String {
    format!(
        r#"<script type="module" {boot}>
const A={{island:"{island}",hydrate:"{hydrate}",hydrated:"{hydrated}",state:"{state}",event:"{event}",app:"{app}",src:"{src}",config:"{config}",suspended:"{suspended}",root:"{root}",scope:"{scope}"}};
const host=()=>(document.__nvHost??={{}});
const islands=()=>(host().islands??={{}});
const isCurrent=(s)=>islands()[s.id]===s;
const mark=(s,st)=>{{s.state=st;if(isCurrent(s))s.root.setAttribute(A.state,st);}};
function parseTrigger(raw){{
  const t=(raw||"").trim().toLowerCase();
  if(t==="visible"||t==="viewport")return[1,"visible"];
  if(t==="idle")return[2,"idle"];
  if(t==="interaction"||t==="interact"||t==="event")return[3,"interaction"];
  if(t==="adaptive")return[4,"adaptive"];
  return[0,"load"];
}}
function activate(el,id,triggerName){{
  el.setAttribute(A.hydrated,"true");
  el.dispatchEvent(new CustomEvent(A.event,{{bubbles:true,detail:{{islandId:id,trigger:triggerName}}}}));
}}
function watch(el,trigger,go){{
  if(trigger===4){{
    const tier=String(document.__nvHost?.deviceTier||document.documentElement?.dataset?.nvTier||"").trim().toLowerCase();
    trigger=tier==="constrained"?3:0;
  }}
  if(trigger===1&&"IntersectionObserver"in window){{
    const io=new IntersectionObserver((es)=>{{if(es.some((e)=>e.isIntersecting)){{io.disconnect();go();}}}},{{rootMargin:"200px"}});
    io.observe(el);
    return()=>io.disconnect();
  }}
  if(trigger===2){{
    const ric=window.requestIdleCallback;
    const t=ric?ric(go,{{timeout:2000}}):setTimeout(go,200);
    return()=>(ric?cancelIdleCallback(t):clearTimeout(t));
  }}
  if(trigger===3){{
    const evs=["pointerdown","focusin","keydown"];
    const off=()=>{{for(const e of evs)el.removeEventListener(e,f,true);}};
    const f=()=>{{off();go();}};
    for(const e of evs)el.addEventListener(e,f,true);
    return off;
  }}
  let live=true;
  queueMicrotask(()=>{{if(live)go();}});
  return()=>{{live=false;}};
}}
function drainReplay(id){{
  const replay=host().replay;
  if(!replay)return;
  if(typeof replay[id]==="function"){{try{{replay[id]();}}catch(_){{}}}}
  delete replay[id];
}}
function effectiveConfig(s){{
  if(!s.pendingReset)return s.config;
  s.pendingReset=false;
  return s.config?s.config+"&reset=1":"reset=1";
}}
function schedule(s){{
  if(s.suspended){{mark(s,"paused");return;}}
  s.cancel=watch(s.el,s.trigger,()=>{{
    s.cancel=null;
    activate(s.el,s.id,s.triggerName);
    load(s);
  }});
}}
async function load(s){{
  if(!isCurrent(s))return;
  if(typeof WebAssembly!=="object"&&!s.el.getAttribute("data-nv-js-src")){{mark(s,"static");return;}}
  mark(s,"loading");
  try{{
    const m=await import(s.src);
    const mods=(host().modules??={{}});
    if(!mods[s.src]){{
      mods[s.src]=Promise.resolve(m.default()).catch((err)=>{{delete mods[s.src];throw err;}});
    }}
    await mods[s.src];
    if(!isCurrent(s)){{s.state="destroyed";return;}}
    const cfg=effectiveConfig(s);
    s.ctrl=m.mount_island(s.app,s.id,cfg);
    mark(s,"mounted");
    if(s.pendingReset){{s.pendingReset=false;s.ctrl.reset();}}
    if(s.suspended){{s.ctrl.suspend();mark(s,"paused");}}
  }}catch(e){{
    if(isCurrent(s))mark(s,"failed");
    console.error("[nv] island "+s.id+" failed to load",e);
  }}
}}
function drop(s){{
  s.cancel?.();
  s.cancel=null;
  const ctrl=s.ctrl;
  s.ctrl=null;
  if(ctrl){{
    try{{ctrl.unmount();}}catch(e){{console.error(e);}}
    try{{ctrl.free?.();}}catch(_){{}}
  }}
  drainReplay(s.id);
  s.root.textContent="";
  s.root.removeAttribute("data-nv-live");
  s.el.removeAttribute(A.hydrated);
  if(isCurrent(s))s.root.setAttribute(A.state,"destroyed");
  s.state="destroyed";
}}
function bootElement(el){{
  const id=el.getAttribute(A.island);
  const src=el.getAttribute(A.src);
  if(!id||!src)return null;
  const all=islands();
  if(all[id])return all[id];
  let root=el.querySelector(":scope > ["+A.root+"]");
  if(!root){{
    root=document.createElement("div");
    root.setAttribute(A.root,"");
    el.appendChild(root);
  }}
  const app=el.getAttribute(A.app)||root.getAttribute(A.app)||"";
  const config=el.getAttribute(A.config)||"";
  const suspended=el.getAttribute(A.suspended)==="true";
  const[trigger,triggerName]=parseTrigger(el.getAttribute(A.hydrate));
  root.id=id;
  root.setAttribute(A.scope,id);
  root.setAttribute(A.app,app);
  const s=all[id]={{owner:0,el,id,app,src,config,trigger,triggerName,generation:0,suspended,pendingReset:false,root,ctrl:null,cancel:null,state:""}};
  mark(s,"pending");
  schedule(s);
  return s;
}}
function boot(scope){{
  const root=scope||document;
  const list=root.querySelectorAll("["+A.island+"]["+A.src+"]");
  const booted=[];
  for(const el of list){{const s=bootElement(el);if(s)booted.push(s);}}
  return booted;
}}
const api={{
  boot,
  get:(id)=>islands()[id]||null,
  suspend(id){{
    const s=islands()[id];
    if(!s||s.suspended||s.state==="failed"||s.state==="destroyed")return false;
    s.suspended=true;
    if(s.ctrl){{
      try{{s.ctrl.suspend();mark(s,"paused");}}catch(e){{mark(s,"failed");console.error("[nv] island "+s.id+" suspend failed",e);return false;}}
    }}else{{
      s.cancel?.();s.cancel=null;
      if(s.state==="pending")mark(s,"paused");
    }}
    return true;
  }},
  resume(id){{
    const s=islands()[id];
    if(!s||!s.suspended||s.state==="failed"||s.state==="destroyed")return false;
    s.suspended=false;
    if(s.ctrl){{
      try{{s.ctrl.resume();mark(s,"resumed");}}catch(e){{mark(s,"failed");console.error("[nv] island "+s.id+" resume failed",e);return false;}}
    }}else if(s.state==="paused"){{
      mark(s,"pending");schedule(s);
    }}
    return true;
  }},
  reset(id){{
    const s=islands()[id];
    if(!s||s.state==="failed"||s.state==="destroyed")return false;
    s.generation=(s.generation+1)>>>0;
    if(s.ctrl){{
      try{{s.ctrl.reset();mark(s,s.suspended?"paused":"mounted");}}catch(e){{mark(s,"failed");console.error("[nv] island "+s.id+" reset failed",e);return false;}}
    }}else{{
      s.pendingReset=true;
    }}
    return true;
  }},
  unmount(id){{
    const all=islands();
    const s=all[id];
    if(!s){{drainReplay(id);return false;}}
    drop(s);
    delete all[id];
    return true;
  }},
}};
host().islandApi=api;
if(document.readyState==="loading"){{
  document.addEventListener("DOMContentLoaded",()=>boot(),{{once:true}});
}}else{{
  boot();
}}
</script>"#,
        boot = attr::BOOT_SCRIPT,
        island = attr::ISLAND,
        hydrate = attr::HYDRATE,
        hydrated = attr::HYDRATED,
        state = attr::STATE,
        event = attr::HYDRATED_EVENT,
        app = attr::APP,
        src = attr::SRC,
        config = attr::CONFIG,
        suspended = attr::SUSPENDED,
        root = MOUNT_ROOT_ATTR,
        scope = MOUNT_ROOT_SCOPE_ATTR,
    )
}

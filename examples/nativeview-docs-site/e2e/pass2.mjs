// Pass-2 behavioral & visual E2E suite for `nativeview-docs` (L2) and `nativeview-docs-site`:
//  - Binary `search.nv-idx` HTTP 200 fetch + `data-search-index-source="binary-fetched"`
//  - Real CDP hover (`cursor: pointer`, declarative `:hover`, no global `opacity: 0.92`) &
//    `:focus-visible` OKLCH focus ring (not hardcoded `#38bdf8`)
//  - Real `Ctrl+K` / trigger search `<dialog>:modal`, immediate `autofocus` on input,
//    `Input.insertText` match highlighting (`[data-search-match="true"]`), single-step
//    `ArrowDown`/`ArrowUp` (`0 -> 1 -> 0`), empty state, `Escape` focus restoration, `Enter` nav
//  - Real `Browser.grantPermissions` clipboard copy + 2s timed `"✓ Copied" -> "Copy"` reset on
//    both docs code blocks and `landing-cli-copy`
//  - ToC click-scroll + `#hash` update + passive rAF scroll-spy without fighting scroll position
//  - Folder chevron collapse without navigating, `:::tabs` Arrow keys, Theme roving focus, Prev/Next
//  - Mobile 390×844: uncrowded navbar, `nativeview_ui::Sheet` left `<dialog>:modal` drawer,
//    collapsible `DocsTocMobile`, search fit, vertical Prev/Next stacking, `scrollWidth <= 390`
//  - Captures all 6 QA screenshots into `shotsDir`.

async function realHover(cdp, selector) {
  const pt = await cdp.eval(`(() => {
    const el = document.querySelector(${JSON.stringify(selector)});
    if (!el) return null;
    const r = el.getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  })()`);
  if (!pt) throw new Error(`realHover: selector not found: ${selector}`);
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseMoved",
    x: pt.x,
    y: pt.y,
  });
  await new Promise((r) => setTimeout(r, 60));
}

export async function realClick(cdp, selector, modifiers = 0) {
  const pt = await cdp.eval(`(() => {
    const all = Array.from(document.querySelectorAll(${JSON.stringify(selector)}));
    const el = all.find((n) => {
      const r = n.getBoundingClientRect();
      return r.width > 0 && r.height > 0;
    }) || all[0];
    if (!el) return null;
    el.scrollIntoView({ block: "center", inline: "nearest" });
    const r = el.getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  })()`);
  if (!pt) throw new Error(`realClick: selector not found: ${selector}`);
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: pt.x, y: pt.y, modifiers });
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x: pt.x,
    y: pt.y,
    button: "left",
    clickCount: 1,
    modifiers,
  });
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: pt.x,
    y: pt.y,
    button: "left",
    clickCount: 1,
    modifiers,
  });
}

export async function realKey(cdp, { key, code, keyCode = 0, modifiers = 0 }) {
  await cdp.send("Input.dispatchKeyEvent", {
    type: "rawKeyDown",
    key,
    code,
    windowsVirtualKeyCode: keyCode,
    nativeVirtualKeyCode: keyCode,
    modifiers,
  });
  await cdp.send("Input.dispatchKeyEvent", {
    type: "keyUp",
    key,
    code,
    windowsVirtualKeyCode: keyCode,
    nativeVirtualKeyCode: keyCode,
    modifiers,
  });
}

function attachNetworkTracker(cdp) {
  const responses = [];
  cdp.ws.addEventListener("message", (ev) => {
    const msg = JSON.parse(typeof ev.data === "string" ? ev.data : ev.data.toString());
    if (msg.method === "Network.responseReceived" && msg.params?.response) {
      responses.push({
        url: msg.params.response.url,
        status: msg.params.response.status,
      });
    }
  });
  return responses;
}

export async function runPass2Scenarios({ createPageCdp, debugPort, origin, shotsDir, path, assert }) {
  console.log("==> Pass-2: Binary search.nv-idx, real autofocus/keyboard/clipboard/scroll-spy, hover/focus & mobile Sheet QA");

  // -------------------------------------------------------------------------
  // A. DESKTOP 1280x800 DOCS PASS-2 BEHAVIORAL & VISUAL QA
  // -------------------------------------------------------------------------
  const { cdp } = await createPageCdp(debugPort);
  await cdp.setViewport(1280, 800, false, 1);
  const netDesktop = attachNetworkTracker(cdp);

  const originUrl = new URL(origin);
  await cdp.send("Browser.grantPermissions", {
    origin: originUrl.origin,
    permissions: ["clipboardReadWrite", "clipboardSanitizedWrite"],
  });

  await cdp.send("Page.addScriptToEvaluateOnNewDocument", {
    source: `
      window.__PASS2_CLS__ = 0;
      try {
        new PerformanceObserver((list) => {
          for (const e of list.getEntries()) {
            if (!e.hadRecentInput) window.__PASS2_CLS__ += e.value;
          }
        }).observe({ type: "layout-shift", buffered: true });
      } catch (_) {}
    `,
  });

  await cdp.navigate(`${origin}/docs/getting-started/quickstart/`);
  await cdp.waitFor(`typeof window.__NV_HYDRATE_DOCS__ === "function"`, 8000, "Pass-2 desktop islands shell ready");
  assert(!(await cdp.eval(`!!window.__NV_DOCS__`)), "Prose quickstart must stay zero-WASM on cold load");
  assert(
    !netDesktop.some((r) => r.url.split("?")[0].endsWith(".wasm")),
    "Expected zero .wasm fetches on cold load of prose quickstart"
  );
  await cdp.eval(`void window.__NV_HYDRATE_DOCS__()`);
  await cdp.waitFor(`!!window.__NV_DOCS__ || !!window.__NV_DOCS_ERROR__`, 12000, "Pass-2 desktop hydration");
  const err = await cdp.eval(`window.__NV_DOCS_ERROR__ || null`);
  assert(!err, `Pass-2 desktop hydration error: ${err}`);

  // 1. Verify search.nv-idx is NOT eagerly fetched on boot (lazy-loaded when Search opens)
  const eagerIdxResp = netDesktop.find((r) => r.url.includes("search.nv-idx"));
  assert(!eagerIdxResp, `Expected search.nv-idx to be lazy-loaded on Search open, not fetched on boot: ${JSON.stringify(eagerIdxResp)}`);
  const initialSearchSource = await cdp.eval(`window.__NV_DOCS__.search_index_source`);
  assert(initialSearchSource === "embedded", `Expected initial search_index_source="embedded", got ${initialSearchSource}`);
  const badHttpDesktop = netDesktop.filter((r) => r.status >= 400 && !(r.status === 404 && r.url.endsWith("/api-manifest.nv-api")));
  assert(badHttpDesktop.length === 0, `Desktop HTTP >= 400 responses: ${JSON.stringify(badHttpDesktop)}`);

  const desktopBoot = await cdp.eval(`({
    mismatches: window.__NV_DOCS__.mismatches,
    replaced: window.__NV_DOCS__.replaced_nodes,
    cls: window.__PASS2_CLS__,
  })`);
  assert(desktopBoot.mismatches === 0 && desktopBoot.replaced === 0, `Desktop hydration drift: ${JSON.stringify(desktopBoot)}`);
  assert(desktopBoot.cls < 0.001, `Desktop CLS=${desktopBoot.cls}`);

  await cdp.eval(`window.__PASS2_ALIVE__ = 1;`);
  await cdp.capturePng(path.join(shotsDir, "desktop-1280-docs-dark.png"));

  // 2. Real mouse hover computed styles & real Tab focus-visible OKLCH ring
  const restSearch = await cdp.eval(`(() => {
    const el = document.querySelector('[data-testid="docs-search-trigger"]');
    const cs = getComputedStyle(el);
    return { bg: cs.backgroundColor, cursor: cs.cursor, opacity: cs.opacity };
  })()`);
  await realHover(cdp, '[data-testid="docs-search-trigger"]');
  const hoverSearch = await cdp.eval(`(() => {
    const el = document.querySelector('[data-testid="docs-search-trigger"]');
    const cs = getComputedStyle(el);
    return { bg: cs.backgroundColor, cursor: cs.cursor, opacity: cs.opacity };
  })()`);
  assert(hoverSearch.cursor === "pointer", `Expected cursor:pointer on search trigger, got ${hoverSearch.cursor}`);
  assert(hoverSearch.opacity === "1", `Expected no global opacity:0.92 hack on hover, got ${hoverSearch.opacity}`);
  assert(hoverSearch.bg !== restSearch.bg, `Expected declarative :hover bg change on search trigger (${restSearch.bg} -> ${hoverSearch.bg})`);

  await cdp.eval(`document.querySelector('[data-testid="docs-brand-link"]').focus()`);
  await realKey(cdp, { key: "Tab", code: "Tab", keyCode: 9 });
  await new Promise((r) => setTimeout(r, 50));
  const focusRing = await cdp.eval(`(() => {
    const el = document.activeElement;
    if (!el) return null;
    const cs = getComputedStyle(el);
    return {
      tid: el.dataset?.testid || el.tagName,
      matchesFocusVisible: el.matches(":focus-visible"),
      outlineStyle: cs.outlineStyle,
      outlineColor: cs.outlineColor,
      outlineWidth: cs.outlineWidth,
      boxShadow: cs.boxShadow,
    };
  })()`);
  assert(focusRing && focusRing.matchesFocusVisible, `Expected :focus-visible after real Tab, got ${JSON.stringify(focusRing)}`);
  assert(
    (focusRing.outlineStyle !== "none" && focusRing.outlineWidth !== "0px") || focusRing.boxShadow !== "none",
    `Expected visible focus ring on Tabbed element: ${JSON.stringify(focusRing)}`
  );
  assert(
    focusRing.outlineColor !== "rgb(56, 189, 248)",
    `Legacy hardcoded #38bdf8 focus ring still present: ${JSON.stringify(focusRing)}`
  );
  console.log(`    ✓ Real hover & :focus-visible verified (ring=${focusRing.outlineColor}, search.nv-idx=200)`);

  // 3. Search Modal: trigger click -> lazy binary search.nv-idx fetch + <dialog>:modal + immediate autofocus + real typing + match highlight + single-step arrows + empty state + Escape focus restore
  await realClick(cdp, '[data-testid="docs-search-trigger"]');
  await cdp.waitFor(
    `(() => {
      const dlg = document.querySelector('[data-testid="docs-search-dialog"]');
      const inp = document.querySelector('[data-testid="docs-search-input"]');
      return !!dlg && dlg.matches(":modal") && document.activeElement === inp;
    })()`,
    4000,
    "search <dialog>:modal open & input autofocus"
  );
  await cdp.waitFor(
    `document.querySelector('[data-testid="docs-root"]')?.getAttribute("data-search-index-source") === "binary-fetched" && window.__NV_DOCS__.search_index_source === "binary-fetched"`,
    6000,
    "lazy binary search.nv-idx fetch upgrade on Search open"
  );
  const idxResp = netDesktop.find((r) => r.url.includes("search.nv-idx"));
  assert(idxResp && idxResp.status === 200, `Expected lazy GET /search.nv-idx HTTP 200 on Search open, got ${JSON.stringify(idxResp)}`);

  await cdp.send("Input.insertText", { text: "button" });
  await cdp.waitFor(
    `!!document.querySelector('[data-testid="docs-search-hit-0"]') && document.querySelectorAll('[data-testid="docs-search-dialog"] [data-search-match="true"]').length >= 1`,
    4000,
    "search results + match highlight spans"
  );
  await cdp.capturePng(path.join(shotsDir, "desktop-1280-search-open.png"));

  const hasSecondHit = await cdp.eval(`!!document.querySelector('[data-testid="docs-search-hit-1"]')`);
  assert(hasSecondHit, "Expected >=2 search hits for 'button' so single-step ArrowDown/ArrowUp is exercised");
  assert(
    (await cdp.eval(`document.querySelector('[data-testid="docs-search-hit-0"]')?.getAttribute("aria-selected")`)) === "true",
    "Expected hit-0 initially selected"
  );
  await realKey(cdp, { key: "ArrowDown", code: "ArrowDown", keyCode: 40 });
  await cdp.waitFor(
    `document.querySelector('[data-testid="docs-search-hit-1"]')?.getAttribute("aria-selected") === "true" && document.querySelector('[data-testid="docs-search-hit-0"]')?.getAttribute("aria-selected") === "false"`,
    3000,
    "single-step ArrowDown 0 -> 1"
  );
  await realKey(cdp, { key: "ArrowUp", code: "ArrowUp", keyCode: 38 });
  await cdp.waitFor(
    `document.querySelector('[data-testid="docs-search-hit-0"]')?.getAttribute("aria-selected") === "true"`,
    3000,
    "single-step ArrowUp 1 -> 0"
  );

  // Empty state (use nonsense query with zero English/Rust trigrams)
  await cdp.eval(`(() => {
    const inp = document.querySelector('[data-testid="docs-search-input"]');
    inp.focus();
    inp.select();
  })()`);
  await cdp.send("Input.insertText", { text: "qqqxjvz" });
  await cdp.waitFor(`!!document.querySelector('[data-testid="docs-search-empty"]')`, 3000, "search empty state");

  // Escape closes & restores focus to trigger
  await realKey(cdp, { key: "Escape", code: "Escape", keyCode: 27 });
  await cdp.waitFor(
    `(() => {
      const dlg = document.querySelector('[data-testid="docs-search-dialog"]');
      return !dlg || !dlg.matches(":modal");
    })()`,
    3000,
    "Escape closes search modal"
  );
  await cdp.waitFor(
    `document.activeElement === document.querySelector('[data-testid="docs-search-trigger"]')`,
    3000,
    "focus restored to docs-search-trigger on Escape"
  );

  // Ctrl+K shortcut opens modal + Enter navigates via SPA
  await realKey(cdp, { key: "k", code: "KeyK", keyCode: 75, modifiers: 2 });
  await cdp.waitFor(
    `(() => {
      const dlg = document.querySelector('[data-testid="docs-search-dialog"]');
      const inp = document.querySelector('[data-testid="docs-search-input"]');
      return !!dlg && dlg.matches(":modal") && document.activeElement === inp;
    })()`,
    4000,
    "Ctrl+K opens search modal with autofocus"
  );
  await cdp.eval(`document.querySelector('[data-testid="docs-search-input"]')?.select()`);
  await cdp.send("Input.insertText", { text: "routing" });
  await cdp.waitFor(
    `document.querySelector('[data-testid="docs-search-hit-0"]')?.textContent?.toLowerCase()?.includes("routing")`,
    4000,
    "routing hit in search modal"
  );
  await realKey(cdp, { key: "Enter", code: "Enter", keyCode: 13 });
  await cdp.waitFor(
    `location.pathname.includes("/guides/routing") && (!document.querySelector('[data-testid="docs-search-dialog"]') || !document.querySelector('[data-testid="docs-search-dialog"]').matches(":modal"))`,
    4000,
    "Enter navigates from search modal"
  );
  assert((await cdp.eval(`window.__PASS2_ALIVE__`)) === 1, "Search Enter caused full reload!");
  console.log("    ✓ Search modal (Ctrl+K, autofocus, match highlights, 0->1->0 arrows, empty state, Escape restore, Enter nav) verified");

  // Return to quickstart for clipboard, ToC, tabs, folder chevron, Prev/Next, and theme checks
  await realClick(cdp, '[data-testid="docs-nav-getting-started-quickstart"]');
  await cdp.waitFor(`location.pathname.includes("/getting-started/quickstart")`, 4000, "return to quickstart");

  // 4. Real Clipboard Copy + 2s timed auto-reset on docs code block (pick visible active KeepAlive pane)
  const copySel = await cdp.eval(`(() => {
    const btn = Array.from(document.querySelectorAll('[data-testid^="docs-code-copy-"]')).find((el) => {
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0;
    });
    return btn ? '[data-testid="' + btn.dataset.testid + '"]' : null;
  })()`);
  assert(copySel, "Missing code block copy button on quickstart");
  assert(
    (await cdp.eval(`document.querySelector(${JSON.stringify(copySel)}).getAttribute("aria-label")`)) === "Copy code to clipboard",
    "Initial copy aria-label must be Copy code to clipboard"
  );
  await realClick(cdp, copySel);
  await cdp.waitFor(
    `document.querySelector(${JSON.stringify(copySel)})?.getAttribute("aria-label") === "Copied to clipboard"`,
    3000,
    "code block copy aria-label switches to Copied to clipboard"
  );
  const clipText = await cdp.eval(`navigator.clipboard.readText()`);
  assert(typeof clipText === "string" && clipText.trim().length > 10, `Expected real clipboard write, got ${JSON.stringify(clipText)}`);
  await cdp.waitFor(
    `document.querySelector(${JSON.stringify(copySel)})?.getAttribute("aria-label") === "Copy code to clipboard"`,
    4000,
    "code block copy aria-label auto-resets to Copy code to clipboard after ~2s"
  );
  console.log(`    ✓ Real clipboard copy (${clipText.trim().length} chars) + 2s auto-reset verified`);

  // 5. ToC Click-Scroll + #hash update + Scroll-Spy without fighting scroll
  const tocSlugs = await cdp.eval(`Array.from(document.querySelectorAll('[data-testid="docs-toc-scroll"] a[data-testid^="docs-toc-"]')).map((el) => el.dataset.testid.replace("docs-toc-", ""))`);
  assert(tocSlugs.length >= 2, `Expected >=2 ToC headings on quickstart, got ${JSON.stringify(tocSlugs)}`);
  const targetSlug = tocSlugs[Math.min(2, tocSlugs.length - 1)];
  await realClick(cdp, `[data-testid="docs-toc-${targetSlug}"]`);
  await cdp.waitFor(
    `location.hash === ${JSON.stringify("#" + targetSlug)} && document.querySelector('[data-testid="docs-toc-' + ${JSON.stringify(targetSlug)} + '"]')?.getAttribute("data-active") === "true"`,
    3000,
    "ToC click updates #hash and active state"
  );
  const activeMainScrollExpr = `Array.from(document.querySelectorAll('[data-testid="docs-main-scroll"]')).find((el) => { const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0; })`;
  const scrollAfterClick = await cdp.eval(`(${activeMainScrollExpr})?.scrollTop ?? 0`);
  assert(scrollAfterClick > 0, `Expected ToC click to scroll docs-main-scroll (>0), got ${scrollAfterClick}`);

  // Manual scroll back to 0 -> scroll-spy updates active anchor to first heading WITHOUT moving scrollTop
  await cdp.send("Page.bringToFront");
  await cdp.eval(`(() => {
    const m = ${activeMainScrollExpr};
    m.scrollTop = 0;
    m.dispatchEvent(new Event("scroll"));
  })()`);
  await cdp.waitFor(
    `document.querySelector('[data-testid="docs-root"]')?.getAttribute("data-anchor") === ${JSON.stringify(tocSlugs[0])}`,
    3000,
    "scroll-spy updates active anchor back to first heading"
  );
  const scrollAfterSpy = await cdp.eval(`(${activeMainScrollExpr})?.scrollTop ?? -1`);
  assert(scrollAfterSpy === 0, `Scroll-spy fought user scroll position: expected 0, got ${scrollAfterSpy}`);
  console.log(`    ✓ ToC click-scroll (#${targetSlug}, scrollTop=${scrollAfterClick}) + scroll-spy verified`);

  // 6. Folder chevron collapse without navigating
  const folderToggle = await cdp.eval(`(() => {
    const btn = document.querySelector('[data-testid^="docs-nav-toggle-"]');
    return btn ? '[data-testid="' + btn.dataset.testid + '"]' : null;
  })()`);
  assert(folderToggle, "Expected sidebar folder chevron toggle button");
  const pathBeforeToggle = await cdp.eval(`location.pathname`);
  assert((await cdp.eval(`document.querySelector(${JSON.stringify(folderToggle)}).getAttribute("aria-expanded")`)) === "true", "Folder should start expanded");
  await realClick(cdp, folderToggle);
  await cdp.waitFor(
    `document.querySelector(${JSON.stringify(folderToggle)})?.getAttribute("aria-expanded") === "false"`,
    3000,
    "folder chevron collapse"
  );
  assert((await cdp.eval(`location.pathname`)) === pathBeforeToggle, "Folder chevron click must NOT navigate");
  await realClick(cdp, folderToggle);
  await cdp.waitFor(
    `document.querySelector(${JSON.stringify(folderToggle)})?.getAttribute("aria-expanded") === "true"`,
    3000,
    "folder chevron re-expand"
  );

  // 7. :::tabs ArrowRight/ArrowLeft + Theme roving focus + Desktop Light screenshot + Prev/Next
  const tabsReady = await cdp.eval(`(() => {
    const tabs = Array.from(document.querySelectorAll('[data-testid^="docs-tabs-"] [role="tab"]')).filter((el) => {
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0;
    });
    if (tabs.length < 2) return false;
    tabs[0].focus();
    return true;
  })()`);
  assert(tabsReady, "Expected >=2 :::tabs on quickstart");
  await realKey(cdp, { key: "ArrowRight", code: "ArrowRight", keyCode: 39 });
  await cdp.waitFor(
    `Array.from(document.querySelectorAll('[data-testid^="docs-tabs-"] [role="tab"]')).filter((el) => el.getBoundingClientRect().width > 0)[1]?.getAttribute("aria-selected") === "true"`,
    3000,
    ":::tabs ArrowRight"
  );
  await realKey(cdp, { key: "ArrowLeft", code: "ArrowLeft", keyCode: 37 });
  await cdp.waitFor(
    `Array.from(document.querySelectorAll('[data-testid^="docs-tabs-"] [role="tab"]')).filter((el) => el.getBoundingClientRect().width > 0)[0]?.getAttribute("aria-selected") === "true"`,
    3000,
    ":::tabs ArrowLeft"
  );

  // Theme toggle group inside desktop Workbench popover: role="radiogroup" + role="radio" + aria-checked + roving tabIndex
  await realClick(cdp, '[data-testid="docs-workbench-toggle"]');
  await cdp.waitFor(`!!document.querySelector('[data-testid="docs-theme-mode"]')`, 3000, "Workbench popover open");
  const themeGroupAria = await cdp.eval(`(() => {
    const group = document.querySelector('[data-testid="docs-theme-mode"]');
    const btns = ["system", "light", "dark"].map((m) => {
      const el = document.querySelector('[data-testid="docs-theme-mode-option-' + m + '"]');
      return el ? { role: el.getAttribute("role"), checked: el.getAttribute("aria-checked"), tabIndex: el.tabIndex } : null;
    });
    return { role: group?.getAttribute("role"), btns };
  })()`);
  assert(
    themeGroupAria.role === "radiogroup"
      && themeGroupAria.btns.every((b) => b && b.role === "radio")
      && themeGroupAria.btns[0].checked === "true"
      && themeGroupAria.btns[0].tabIndex === 0
      && themeGroupAria.btns[1].tabIndex === -1
      && themeGroupAria.btns[2].tabIndex === -1,
    `Expected theme radiogroup with roving tabIndex + aria-checked: ${JSON.stringify(themeGroupAria)}`
  );
  await cdp.eval(`document.querySelector('[data-testid="docs-theme-mode-option-light"]').focus()`);
  await realKey(cdp, { key: "Enter", code: "Enter", keyCode: 13 });
  await cdp.waitFor(
    `window.__NV_DOCS__.theme_mode === "light" && window.__NV_DOCS__.dark_mode === false && document.documentElement.getAttribute("data-nv-appearance") === "light" && document.querySelector('[data-testid="docs-theme-mode-option-light"]')?.getAttribute("aria-checked") === "true"`,
    3000,
    "Theme Enter -> Light + data-nv-appearance + aria-checked"
  );
  await cdp.eval(`document.querySelector('[data-testid="docs-theme-mode-option-dark"]').focus()`);
  await realKey(cdp, { key: " ", code: "Space", keyCode: 32 });
  await cdp.waitFor(
    `window.__NV_DOCS__.theme_mode === "dark" && window.__NV_DOCS__.dark_mode === true && document.documentElement.getAttribute("data-nv-appearance") === "dark" && document.querySelector('[data-testid="docs-theme-mode-option-dark"]')?.getAttribute("aria-checked") === "true"`,
    3000,
    "Theme Space -> Dark + data-nv-appearance + aria-checked"
  );
  await realClick(cdp, '[data-testid="docs-theme-mode-option-light"]');
  await cdp.waitFor(
    `window.__NV_DOCS__.theme_mode === "light" && window.__NV_DOCS__.dark_mode === false`,
    3000,
    "Theme Click -> Light"
  );
  await realKey(cdp, { key: "Escape", code: "Escape", keyCode: 27 });
  await cdp.waitFor(`!document.querySelector('[data-testid="docs-theme-mode"]')`, 3000, "Workbench close before light screenshot");
  await cdp.eval(`document.activeElement?.blur()`);
  await cdp.capturePng(path.join(shotsDir, "desktop-1280-docs-light.png"));
  await realClick(cdp, '[data-testid="docs-workbench-toggle"]');
  await cdp.waitFor(`!!document.querySelector('[data-testid="docs-theme-mode-option-system"]')`, 3000, "Workbench reopen for system restore");
  await realClick(cdp, '[data-testid="docs-theme-mode-option-system"]');
  await cdp.waitFor(`window.__NV_DOCS__.theme_mode === "system" && window.__NV_DOCS__.dark_mode === true && document.documentElement.getAttribute("data-nv-appearance") === "dark"`, 3000, "Theme restore System");
  await realKey(cdp, { key: "Escape", code: "Escape", keyCode: 27 });
  await cdp.waitFor(`!document.querySelector('[data-testid="docs-theme-mode"]')`, 3000, "Workbench close after system restore");

  // Cmd+click and Ctrl+click on an internal docs link must NOT prevent default AND must NOT
  // also trigger client-side SPA navigation in the current tab.
  const beforeNext = await cdp.eval(`location.pathname`);
  // On macOS Chrome, Ctrl+click dispatches `contextmenu` rather than `click`, so only test Cmd+click on Darwin.
  const modClicks = process.platform === "darwin" ? [["Cmd+click", 4]] : [["Cmd+click", 4], ["Ctrl+click", 2]];
  for (const [label, mod] of modClicks) {
    await cdp.eval(`(() => {
      const a = Array.from(document.querySelectorAll('[data-testid="docs-next-link"]')).find((el) => {
        const r = el.getBoundingClientRect();
        return r.width > 0 && r.height > 0;
      });
      window.__MOD_LINK_RESULT__ = null;
      const onDocClick = (ev) => {
        if (a && a.contains(ev.target)) {
          window.__MOD_LINK_RESULT__ = { seen: true, preventedByApp: ev.defaultPrevented, meta: ev.metaKey, ctrl: ev.ctrlKey };
          ev.preventDefault();
          document.removeEventListener("click", onDocClick, false);
        }
      };
      document.addEventListener("click", onDocClick, false);
    })()`);
    await realClick(cdp, '[data-testid="docs-next-link"]', mod);
    await cdp.waitFor(`!!window.__MOD_LINK_RESULT__`, 3000, `${label} observed on docs-next-link`);
    await new Promise((r) => setTimeout(r, 150));
    const modRes = await cdp.eval(`({ res: window.__MOD_LINK_RESULT__, path: location.pathname })`);
    assert(
      modRes.res?.seen && modRes.res.preventedByApp === false && modRes.path === beforeNext,
      `${label} must not preventDefault or client-side navigate: ${JSON.stringify(modRes)}`
    );
  }

  // Prev/Next navigation + history.back() (popstate) preserves binary search.nv-idx
  await realClick(cdp, '[data-testid="docs-next-link"]');
  await cdp.waitFor(`location.pathname !== ${JSON.stringify(beforeNext)}`, 4000, "Next page navigation");
  await cdp.eval(`history.back()`);
  await cdp.waitFor(`location.pathname === ${JSON.stringify(beforeNext)}`, 4000, "history.back() popstate to quickstart");
  await cdp.waitFor(
    `window.__NV_DOCS__.search_index_source === "binary-fetched" && document.querySelector('[data-testid="docs-root"]')?.getAttribute("data-search-index-source") === "binary-fetched"`,
    3000,
    "binary search.nv-idx preserved across popstate"
  );
  await realKey(cdp, { key: "k", code: "KeyK", keyCode: 75, modifiers: 2 });
  await cdp.waitFor(
    `document.querySelector('[data-testid="docs-search-dialog"]')?.matches(":modal") === true && document.activeElement === document.querySelector('[data-testid="docs-search-input"]')`,
    4000,
    "Ctrl+K opens search after popstate"
  );
  await cdp.send("Input.insertText", { text: "button" });
  await cdp.waitFor(`!!document.querySelector('[data-testid="docs-search-hit-0"]')`, 4000, "binary search hits after popstate");
  await realKey(cdp, { key: "Escape", code: "Escape", keyCode: 27 });
  await cdp.waitFor(
    `(() => { const d = document.querySelector('[data-testid="docs-search-dialog"]'); return !d || !d.matches(":modal"); })()`,
    3000,
    "Escape closes post-popstate search modal"
  );

  // 8. Landing `landing-cli-copy` real clipboard + 2s auto-reset + external link NOT defaultPrevented
  await realClick(cdp, '[data-testid="docs-brand-link"]');
  await cdp.waitFor(`!!document.querySelector('[data-testid="landing-cli-copy"]')`, 4000, "SPA back to landing");
  await realClick(cdp, '[data-testid="landing-cli-copy"]');
  await cdp.waitFor(
    `document.querySelector('[data-testid="landing-cli-copy"]')?.textContent?.trim() === "✓ Copied"`,
    3000,
    "landing-cli-copy switches to ✓ Copied"
  );
  const cliClip = await cdp.eval(`navigator.clipboard.readText()`);
  assert(cliClip === "cargo nv dev", `Expected CLI clipboard text, got ${JSON.stringify(cliClip)}`);
  await cdp.waitFor(
    `document.querySelector('[data-testid="landing-cli-copy"]')?.textContent?.trim() === "Copy"`,
    4000,
    "landing-cli-copy auto-resets to Copy"
  );

  const extSel = '[data-testid="landing-footer"] a[href^="https://github.com"]';
  const extInfo = await cdp.eval(`(() => {
    const a = document.querySelector(${JSON.stringify(extSel)});
    if (!a) return null;
    window.__EXT_LINK_RESULT__ = null;
    const onDocClick = (ev) => {
      if (a.contains(ev.target)) {
        window.__EXT_LINK_RESULT__ = { seen: true, preventedByApp: ev.defaultPrevented };
        ev.preventDefault();
        document.removeEventListener("click", onDocClick, false);
      }
    };
    document.addEventListener("click", onDocClick, false);
    return { href: a.getAttribute("href"), hardNav: a.getAttribute("data-nv-hard-nav") };
  })()`);
  assert(extInfo && extInfo.hardNav === "true", `Expected external footer link with data-nv-hard-nav="true", got ${JSON.stringify(extInfo)}`);
  await realClick(cdp, extSel);
  await cdp.waitFor(`!!window.__EXT_LINK_RESULT__`, 3000, "external footer link click observed");
  const extResult = await cdp.eval(`window.__EXT_LINK_RESULT__`);
  assert(
    extResult && extResult.seen && extResult.preventedByApp === false,
    `External link click was swallowed (defaultPrevented=true): ${JSON.stringify(extResult)}`
  );
  console.log("    ✓ Folder chevron, :::tabs arrows, Theme toggle group, popstate search, external link, and landing-cli-copy verified");

  assert(cdp.consoleErrors.length === 0, `Pass-2 desktop console errors: ${cdp.consoleErrors.join(" | ")}`);
  assert(cdp.pageErrors.length === 0, `Pass-2 desktop page errors: ${cdp.pageErrors.join(" | ")}`);
  cdp.close();

  // -------------------------------------------------------------------------
  // B. MOBILE 390x844 DOCS PASS-2 BEHAVIORAL & VISUAL QA
  // -------------------------------------------------------------------------
  const { cdp: mob } = await createPageCdp(debugPort);
  await mob.send("Page.bringToFront");
  await mob.setViewport(390, 844, true, 2);
  const netMob = attachNetworkTracker(mob);
  await mob.navigate(`${origin}/docs/getting-started/quickstart/`);
  await mob.waitFor(`typeof window.__NV_HYDRATE_DOCS__ === "function"`, 8000, "Pass-2 mobile islands shell ready");
  assert(!(await mob.eval(`!!window.__NV_DOCS__`)), "Mobile prose quickstart must stay zero-WASM on cold load");
  await mob.eval(`void window.__NV_HYDRATE_DOCS__()`);
  await mob.waitFor(`!!window.__NV_DOCS__ || !!window.__NV_DOCS_ERROR__`, 12000, "Pass-2 mobile hydration");
  assert(
    !netMob.some((r) => r.url.includes("search.nv-idx")),
    "Expected mobile search.nv-idx to be lazy-loaded on Search open, not fetched on boot"
  );

  const mobLayout = await mob.eval(`(() => {
    const rect = (sel) => {
      const el = document.querySelector(sel);
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height };
    };
    return {
      scrollWidth: document.documentElement.scrollWidth,
      mismatches: window.__NV_DOCS__.mismatches,
      menu: rect('[data-testid="docs-mobile-menu-toggle"]'),
      brand: rect('[data-testid="docs-brand-link"]'),
      search: rect('[data-testid="docs-search-trigger"]'),
      theme: rect('[data-testid="docs-theme-toggle"]'),
      tocMobile: rect('[data-testid="docs-toc-mobile"]'),
      prev: rect('[data-testid="docs-prev-link"]'),
      next: rect('[data-testid="docs-next-link"]'),
    };
  })()`);
  assert(mobLayout.mismatches === 0, `Mobile hydration mismatches: ${mobLayout.mismatches}`);
  assert(mobLayout.scrollWidth <= 390, `Mobile horizontal overflow: scrollWidth=${mobLayout.scrollWidth}`);
  assert(mobLayout.menu && mobLayout.brand && mobLayout.search && mobLayout.theme, `Missing mobile navbar controls: ${JSON.stringify(mobLayout)}`);
  assert(mobLayout.menu.right <= mobLayout.brand.left + 1, `Menu overlaps brand: ${JSON.stringify(mobLayout)}`);
  assert(mobLayout.brand.right <= mobLayout.search.left + 1, `Brand overlaps search: ${JSON.stringify(mobLayout)}`);
  assert(mobLayout.search.right <= mobLayout.theme.left + 1, `Search overlaps theme toggle: ${JSON.stringify(mobLayout)}`);
  assert(mobLayout.theme.right <= 390.5, `Theme toggle clipped past 390px: right=${mobLayout.theme.right}`);
  const centerGap = mobLayout.search.left - mobLayout.brand.right;
  assert(centerGap >= 12, `Mobile navbar too crowded (brand->search gap=${centerGap.toFixed(1)}px): ${JSON.stringify(mobLayout)}`);
  assert(mobLayout.tocMobile && mobLayout.tocMobile.height > 0, `Expected visible DocsTocMobile at 390px: ${JSON.stringify(mobLayout.tocMobile)}`);
  assert(
    mobLayout.prev && mobLayout.next && mobLayout.next.top >= mobLayout.prev.bottom - 1,
    `Expected vertical Prev/Next stacking at 390px: prev=${JSON.stringify(mobLayout.prev)} next=${JSON.stringify(mobLayout.next)}`
  );
  await mob.capturePng(path.join(shotsDir, "mobile-390-docs-dark.png"));

  // Narrow 320px viewport check: all navbar controls must stay non-overlapping within 320px
  await mob.setViewport(320, 568, true, 2);
  await mob.eval(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
  const narrow320 = await mob.eval(`(() => {
    const rect = (sel) => {
      const el = document.querySelector(sel);
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { left: r.left, right: r.right, width: r.width };
    };
    return {
      scrollWidth: document.documentElement.scrollWidth,
      menu: rect('[data-testid="docs-mobile-menu-toggle"]'),
      brand: rect('[data-testid="docs-brand-link"]'),
      locale: rect('[data-testid="docs-locale-switcher"]'),
      lang: rect('[data-testid="docs-language"]'),
      search: rect('[data-testid="docs-search-trigger"]'),
      theme: rect('[data-testid="docs-theme-toggle"]'),
    };
  })()`);
  assert(narrow320.scrollWidth <= 320, `320px horizontal overflow: scrollWidth=${narrow320.scrollWidth}`);
  assert(
    narrow320.menu && narrow320.brand && narrow320.locale && narrow320.lang && narrow320.search && narrow320.theme,
    `320px missing navbar controls: ${JSON.stringify(narrow320)}`
  );
  assert(narrow320.menu.right <= narrow320.brand.left + 0.5, `320px menu overlaps brand: ${JSON.stringify(narrow320)}`);
  assert(narrow320.brand.right <= narrow320.locale.left + 0.5, `320px brand overlaps locale switcher: ${JSON.stringify(narrow320)}`);
  assert(narrow320.locale.right <= narrow320.lang.left + 0.5, `320px locale overlaps language menu: ${JSON.stringify(narrow320)}`);
  assert(narrow320.lang.right <= narrow320.search.left + 0.5, `320px language overlaps search: ${JSON.stringify(narrow320)}`);
  assert(narrow320.search.right <= narrow320.theme.left + 0.5, `320px search overlaps theme: ${JSON.stringify(narrow320)}`);
  assert(narrow320.theme.right <= 320.5, `320px theme clipped: ${JSON.stringify(narrow320)}`);
  await mob.capturePng(path.join(shotsDir, "mobile-320-docs-dark.png"));
  await mob.setViewport(390, 844, true, 2);
  await mob.eval(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);

  // Mobile Sheet drawer (<dialog>:modal left-anchored)
  await realClick(mob, '[data-testid="docs-mobile-menu-toggle"]');
  await mob.waitFor(
    `(() => {
      const d = document.querySelector('[data-testid="docs-sidebar-drawer"]');
      return d?.matches(":modal") === true && Math.abs(d.getBoundingClientRect().left) <= 1;
    })()`,
    4000,
    "mobile Sheet drawer opens as <dialog>:modal and settles at left=0"
  );
  const drawerRect = await mob.eval(`(() => {
    const r = document.querySelector('[data-testid="docs-sidebar-drawer"]').getBoundingClientRect();
    return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height };
  })()`);
  assert(Math.abs(drawerRect.left) <= 1 && drawerRect.width <= 350 && drawerRect.height >= 800, `Drawer geometry unexpected: ${JSON.stringify(drawerRect)}`);
  await mob.capturePng(path.join(shotsDir, "mobile-390-drawer-open.png"));

  await realKey(mob, { key: "Escape", code: "Escape", keyCode: 27 });
  await mob.waitFor(
    `(() => { const d = document.querySelector('[data-testid="docs-sidebar-drawer"]'); return !d || !d.matches(":modal"); })()`,
    3000,
    "Escape closes mobile Sheet drawer"
  );
  await mob.waitFor(
    `document.activeElement === document.querySelector('[data-testid="docs-mobile-menu-toggle"]')`,
    3000,
    "mobile Sheet drawer Escape restores focus to menu toggle"
  );

  // Mobile DocsTocMobile disclosure expand -> jump -> collapse
  await realClick(mob, '[data-testid="docs-toc-mobile"] summary');
  await mob.waitFor(`!!document.querySelector('[data-testid="docs-toc-mobile"][open]') && !!document.querySelector('[data-testid="docs-toc-mobile"] a[data-testid^="docs-toc-mobile-"]')`, 3000, "DocsTocMobile expand");
  await realClick(mob, '[data-testid="docs-toc-mobile"] a[data-testid^="docs-toc-mobile-"]');
  await mob.waitFor(`!document.querySelector('[data-testid="docs-toc-mobile"][open]')`, 3000, "DocsTocMobile collapse on click");

  // Mobile search modal fits 390px + autofocus + lazy search.nv-idx fetch
  await realClick(mob, '[data-testid="docs-search-trigger"]');
  await mob.waitFor(
    `(() => {
      const d = document.querySelector('[data-testid="docs-search-dialog"]');
      const i = document.querySelector('[data-testid="docs-search-input"]');
      return !!d && d.matches(":modal") && document.activeElement === i;
    })()`,
    4000,
    "mobile search modal open & autofocus"
  );
  await mob.waitFor(
    `document.querySelector('[data-testid="docs-root"]')?.getAttribute("data-search-index-source") === "binary-fetched"`,
    6000,
    "Mobile lazy binary search index fetch on Search open"
  );
  await mob.send("Input.insertText", { text: "button" });
  await mob.waitFor(`!!document.querySelector('[data-testid="docs-search-hit-0"]')`, 4000, "mobile search hits");
  const mobSearchRect = await mob.eval(`(() => {
    const r = document.querySelector('[data-testid="docs-search-dialog"]').getBoundingClientRect();
    return { left: r.left, right: r.right, width: r.width };
  })()`);
  assert(mobSearchRect.left >= 0 && mobSearchRect.right <= 390.5, `Mobile search modal overflows 390px: ${JSON.stringify(mobSearchRect)}`);
  await mob.capturePng(path.join(shotsDir, "mobile-390-search-open.png"));
  await realKey(mob, { key: "Escape", code: "Escape", keyCode: 27 });
  await mob.waitFor(
    `(() => { const d = document.querySelector('[data-testid="docs-search-dialog"]'); return (!d || !d.matches(":modal")) && document.activeElement === document.querySelector('[data-testid="docs-search-trigger"]'); })()`,
    3000,
    "mobile search Escape closes modal and restores focus to trigger"
  );

  const badHttpMob = netMob.filter((r) => r.status >= 400 && !(r.status === 404 && r.url.endsWith("/api-manifest.nv-api")));
  assert(badHttpMob.length === 0, `Mobile HTTP >= 400 responses: ${JSON.stringify(badHttpMob)}`);
  assert(mob.consoleErrors.length === 0, `Pass-2 mobile console errors: ${mob.consoleErrors.join(" | ")}`);
  assert(mob.pageErrors.length === 0, `Pass-2 mobile page errors: ${mob.pageErrors.join(" | ")}`);
  mob.close();
  console.log(`    ✓ Mobile 390×844 QA verified (gap=${centerGap.toFixed(1)}px, Sheet modal, DocsTocMobile, search fit, Prev/Next stack)`);
}

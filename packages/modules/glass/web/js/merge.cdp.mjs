import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { connectFirstPage, evalJs, findChromeBinary, launchHeadlessChrome, stopChrome } from '../../../../../hosts/web-shell/e2e/cdp.mjs';
import { decodePngBuffer } from '../../../../../hosts/web-shell/e2e/golden_png.mjs';

const chrome = await launchHeadlessChrome(findChromeBinary());
try {
  const cdp = await connectFirstPage(chrome);
  await cdp.send('Emulation.setEmulatedMedia', { features: [
    { name: 'prefers-reduced-motion', value: 'reduce' },
    { name: 'prefers-color-scheme', value: 'dark' },
  ] });
  const src = readFileSync(new URL('./merge.js', import.meta.url), 'utf8');
  await evalJs(cdp, `(async () => {
    const { decoration, configure, lens, updateContainer } = await import('data:text/javascript;base64,${Buffer.from(src).toString('base64')}');
    document.body.innerHTML = '<style>body{margin:0;background:#152845}section{display:flex;gap:6px;margin:20px;width:max-content}button{padding:0;width:64px;height:64px;border:none;border-radius:32px;background:var(--nv-glass-wash);color:white;font-size:26px;--nv-glass-wash:rgba(255,255,255,.35);--nv-glass-filter:blur(8px);--nv-glass-rim:.8;transition:transform 180ms}</style><section><button>−</button><button>♡</button><button>+</button></section>';
    window.applyLens = lens;
    window.rekey = updateContainer;
    window.buttons = [...document.querySelectorAll('button')];
    window.redraw = spacing => buttons.forEach(el => {
      if (!el.firstElementChild) el.append(decoration());
      configure(el.firstElementChild, 1, 0, spacing, true, true);
    });
    redraw(32);
  })()`);
  const sample = async (label) => {
    await evalJs(cdp, 'new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>resolve(true))))');
    const { data } = await cdp.send('Page.captureScreenshot', { format: 'png', clip: { x: 0, y: 0, width: 244, height: 104, scale: 1 } });
    const png = Buffer.from(data, 'base64');
    if (process.env.NV_GLASS_CAPTURE) writeFileSync(`${process.env.NV_GLASS_CAPTURE}-${label}.png`, png);
    const { width, rgba } = decodePngBuffer(png);
    return rgba[4 * (width * 52 + 87)];
  };
  const joined = await sample('joined');
  assert.equal(await evalJs(cdp, 'getComputedStyle(buttons[0]).transitionDuration'), '0s');
  assert.equal(await evalJs(cdp, 'document.elementFromPoint(52,52)===buttons[0]'), true);
  await evalJs(cdp, 'redraw(0)');
  const apart = await sample('apart');
  assert.ok(joined > apart + 30, `expected a bridge at the midpoint, red channel ${joined} vs ${apart}`);
  assert.equal(await evalJs(cdp, 'document.querySelectorAll("style[data-nv-glass]").length'), 1);
  await evalJs(cdp, `document.documentElement.style.colorScheme = "light";
    window.root = buttons[0].parentElement;
    buttons[0].style.display = "none";
    buttons[0].style.setProperty("--nv-glass-wash", "red");
    buttons[1].style.setProperty("--nv-glass-wash", "blue");
    buttons[2].style.setProperty("--nv-glass-wash", "green");
    rekey(root, 9, 32);
    applyLens(buttons[1].firstElementChild, "scope-nv-glass-1", '<defs><filter id="scope-nv-glass-1"/></defs>');`);
  await sample('mixed');
  assert.equal(await evalJs(cdp, 'getComputedStyle(root.lastElementChild).colorScheme'), 'light');
  const gradient = await evalJs(cdp, 'root.lastElementChild.style.backgroundImage');
  assert.match(gradient, /blue/);
  assert.match(gradient, /green/);
  assert.doesNotMatch(gradient, /red/);
  assert.equal(await evalJs(cdp, 'document.querySelectorAll("filter").length'), 0);
  const iconTop = () => evalJs(cdp, '(() => {const r=document.createRange(); r.selectNodeContents(buttons[1].firstChild); return r.getBoundingClientRect().top;})()');
  const top = await iconTop();
  await evalJs(cdp, 'buttons[2].style.display="none"');
  await sample('solo');
  assert.equal(await iconTop(), top, 'restoring the filter must not shift button content');
  assert.equal(await evalJs(cdp, 'getComputedStyle(buttons[1]).backgroundColor'), 'rgb(0, 0, 255)');
  assert.equal(await evalJs(cdp, 'document.querySelectorAll("#scope-nv-glass-1").length'), 1);
  assert.equal(await evalJs(cdp, 'getComputedStyle(buttons[1]).getPropertyValue("--nv-glass-lens")'), 'url(#scope-nv-glass-1)');
  await evalJs(cdp, 'buttons[2].style.display=""');
  await sample('rejoined');
  assert.equal(await evalJs(cdp, 'document.querySelectorAll("filter").length'), 0);
  // Scrolling a container holding merged glass controls repaints the union layer at the new scrolled position.
  await evalJs(cdp, `
    window.scrollHost = document.createElement("div");
    scrollHost.style.cssText = "position:relative;width:220px;height:110px;margin:10px;overflow:hidden";
    window.scroller = document.createElement("div");
    scroller.style.cssText = "width:220px;height:110px;overflow-y:auto";
    const track = document.createElement("div");
    track.style.cssText = "padding-top:44px;height:260px;display:flex;gap:6px;align-items:flex-start";
    const makeBtn = (label) => {
      const b = document.createElement("button");
      b.textContent = label;
      b.style.cssText = "padding:0;width:64px;height:64px;border:none;border-radius:32px;background:var(--nv-glass-wash);color:white;--nv-glass-wash:rgba(255,255,255,.35);--nv-glass-filter:blur(8px);--nv-glass-rim:.8";
      const d = document.createElement("nv-glass-decoration");
      b.append(d);
      return [b, d];
    };
    const [sb1, sd1] = makeBtn("A");
    const [sb2, sd2] = makeBtn("B");
    track.append(sb1, sb2);
    scroller.append(track);
    scrollHost.append(scroller);
    document.body.append(scrollHost);
    window.scrollBtns = [sb1, sb2];
    window.rekey(scrollHost, 42, 32);
    for (const d of [sd1, sd2]) {
      d.inherited = true; d.interactive = false; d.depth = 3; d.key = 42; d.spacing = 32; d.join();
    }
  `);
  await sample('scroll-before');
  const beforeLayerTop = await evalJs(cdp, 'scrollHost.querySelector("[data-nv-decoration]").getBoundingClientRect().top');
  const beforeDelta = await evalJs(cdp, 'Math.abs(scrollHost.querySelector("[data-nv-decoration]").getBoundingClientRect().top - scrollBtns[0].getBoundingClientRect().top)');
  assert.ok(beforeDelta < 1, `expected layer aligned before scroll, delta=${beforeDelta}`);
  await evalJs(cdp, 'scroller.scrollTop = 36');
  await sample('scroll-after');
  const afterLayerTop = await evalJs(cdp, 'scrollHost.querySelector("[data-nv-decoration]").getBoundingClientRect().top');
  const afterDelta = await evalJs(cdp, 'Math.abs(scrollHost.querySelector("[data-nv-decoration]").getBoundingClientRect().top - scrollBtns[0].getBoundingClientRect().top)');
  assert.ok(afterLayerTop < beforeLayerTop - 30, `expected layer to move with scroll, before=${beforeLayerTop} after=${afterLayerTop}`);
  assert.ok(afterDelta < 1, `expected layer repainted to scrolled position, delta=${afterDelta}`);
  await evalJs(cdp, 'scrollHost.remove()');
  // ShadowRoot internal scroll events (composed: false) also repaint the merged union cleanly.
  await evalJs(cdp, `
    window.shadowShell = document.createElement("div");
    const sr = shadowShell.attachShadow({ mode: "open" });
    window.shadowRootRef = sr;
    window.shadowGlassHost = document.createElement("div");
    shadowGlassHost.style.cssText = "position:relative;width:220px;height:110px;margin:10px;overflow:hidden";
    window.shadowScroller = document.createElement("div");
    shadowScroller.style.cssText = "width:220px;height:110px;overflow-y:auto";
    const sTrack = document.createElement("div");
    sTrack.style.cssText = "padding-top:44px;height:260px;display:flex;gap:6px;align-items:flex-start";
    const makeShadowBtn = (label) => {
      const b = document.createElement("button");
      b.textContent = label;
      b.style.cssText = "padding:0;width:64px;height:64px;border:none;border-radius:32px;background:var(--nv-glass-wash);color:white;--nv-glass-wash:rgba(255,255,255,.35);--nv-glass-filter:blur(8px);--nv-glass-rim:.8";
      const d = document.createElement("nv-glass-decoration");
      b.append(d);
      return [b, d];
    };
    const [ssb1, ssd1] = makeShadowBtn("S1");
    const [ssb2, ssd2] = makeShadowBtn("S2");
    sTrack.append(ssb1, ssb2);
    shadowScroller.append(sTrack);
    shadowGlassHost.append(shadowScroller);
    sr.append(shadowGlassHost);
    document.body.append(shadowShell);
    window.shadowBtns = [ssb1, ssb2];
    window.rekey(shadowGlassHost, 77, 32);
    for (const d of [ssd1, ssd2]) {
      d.inherited = true; d.interactive = false; d.depth = 3; d.key = 77; d.spacing = 32; d.join();
    }
  `);
  await sample('shadow-scroll-before');
  const sBeforeTop = await evalJs(cdp, 'shadowGlassHost.querySelector("[data-nv-decoration]").getBoundingClientRect().top');
  const sBeforeDelta = await evalJs(cdp, 'Math.abs(shadowGlassHost.querySelector("[data-nv-decoration]").getBoundingClientRect().top - shadowBtns[0].getBoundingClientRect().top)');
  assert.ok(sBeforeDelta < 1, `expected shadow layer aligned before scroll, delta=${sBeforeDelta}`);
  await evalJs(cdp, 'shadowScroller.scrollTop = 36');
  await sample('shadow-scroll-after');
  const sAfterTop = await evalJs(cdp, 'shadowGlassHost.querySelector("[data-nv-decoration]").getBoundingClientRect().top');
  const sAfterDelta = await evalJs(cdp, 'Math.abs(shadowGlassHost.querySelector("[data-nv-decoration]").getBoundingClientRect().top - shadowBtns[0].getBoundingClientRect().top)');
  assert.ok(sAfterTop < sBeforeTop - 30, `expected shadow layer to move with scroll, before=${sBeforeTop} after=${sAfterTop}`);
  assert.ok(sAfterDelta < 1, `expected shadow layer repainted to scrolled position, delta=${sAfterDelta}`);
  await evalJs(cdp, 'shadowShell.remove()');
  assert.equal(await evalJs(cdp, 'shadowRootRef.querySelectorAll("[data-nv-glass-root]").length'), 0);
  await evalJs(cdp, 'buttons[0].remove(); buttons[2].remove()');
  await evalJs(cdp, 'applyLens(buttons[1].firstElementChild,"scope-nv-glass-1","")');
  assert.equal(await evalJs(cdp, 'document.querySelectorAll("filter").length'), 0);
  assert.equal(await evalJs(cdp, 'buttons[1].hasAttribute("data-nv-glass-merged")'), false);
  await evalJs(cdp, 'buttons[1].remove()');
  assert.equal(await evalJs(cdp, 'document.querySelectorAll("[data-nv-glass-root]").length'), 0);
  await evalJs(cdp, `window.solo = document.createElement("button");
    document.body.append(solo);
    const marker = document.createElement("nv-glass-decoration");
    solo.append(marker);
    applyLens(marker, "second-surface-1", '<defs><filter id="second-surface-1"/></defs>');
    solo.setAttribute("style", "opacity:.8;transform:translateX(6px);backdrop-filter:blur(8px) var(--nv-glass-lens, )");`);
  assert.equal(await evalJs(cdp, 'solo.style.getPropertyValue("--nv-glass-lens")'), '');
  assert.match(await evalJs(cdp, 'getComputedStyle(solo).backdropFilter'), /second-surface-1/);
  await evalJs(cdp, 'solo.remove()');
  assert.equal(await evalJs(cdp, 'Array.from(document.querySelector("style[data-nv-glass]").sheet.cssRules).some(rule=>rule.cssText.includes("second-surface-1"))'), false);
  console.log({ joined, apart, standaloneStyleRewrite: 'pass', hitTesting: 'pass', reducedMotion: 'pass', teardown: 'pass' });
  cdp.close();
} finally {
  await stopChrome(chrome);
}

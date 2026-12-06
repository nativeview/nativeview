/**
 * Real headless Chromium E2E for `nativeview-linking-web` (generated `export_linking_web_host!`
 * binding over `web/js/host.js`, ADR-018), driven through the dev-bundle probe
 * `host_services_linking` (the active host's `ServiceSlots` `LinkingBackend`).
 *
 * Verifies:
 *  1. The launch URL is offered once per host instance: Studio drains it on bind (`take` is
 *     `null`), a reinstalled (fresh) host offers the page's boot URL once.
 *  2. `can_open_url`: contract policy in Rust (`http(s)://`, `mailto:`, `tel:` only; malformed is
 *     `InvalidArg`), `false` without `window.open`.
 *  3. `open_url`: trimmed URL reaches `window.open(url, '_blank', 'noopener,noreferrer')`;
 *     dangerous schemes are `InvalidArg` without touching `window.open`; a missing `window.open`
 *     is `Unsupported`, a throwing one maps through `fromDomError` (`SecurityError` ->
 *     `PermissionDenied`, anything else `Unsupported`).
 *  4. Per-call cost of `can_open_url` through the generated binding.
 */

const SURFACE = 1;
const UNSUPPORTED = -2;
const PERMISSION_DENIED = -3;
const INVALID_ARG = -4;

export async function runLinkingWebSuite({ cdp, evalJs, waitForCondition }) {
  console.log("  [Linking] generated web host binding (window.open, launch URL, contract policy)");
  await waitForCondition(
    cdp,
    "linking probe export",
    () => typeof window.__nvWasmMod?.host_services_linking === "function"
  );
  const r = await evalJs(
    cdp,
    `(() => {
      const call = (op, url = '') => window.__nvWasmMod.host_services_linking(${SURFACE}, op, url);
      const boot = performance.getEntriesByType('navigation')[0]?.name ?? '';
      const out = { boot };
      out.takeAfterBind = call('take');
      out.reinstall = call('reinstall');
      out.takeReplay = call('take');
      out.takeAgain = call('take');
      const can = (u) => call('can', u);
      out.can = {
        https: can('https://nv.dev/docs'),
        upper: can('HTTP://example.com'),
        mailto: can('mailto:team@nv.dev'),
        tel: can('tel:+15551234567'),
        noAuthority: can('http:example.com'),
        js: can('javascript:alert(1)'),
        data: can('data:text/html,hi'),
        file: can('file:///etc/passwd'),
        custom: can('nv://doc/1'),
        blank: can('   '),
        spaced: can('https://nv.dev/a b'),
      };
      const realOpen = window.open;
      const calls = [];
      try {
        window.open = (...args) => { calls.push(args); return null; };
        out.openOk = call('open', '  https://nv.dev/docs?q=1  ');
        out.openJs = call('open', 'javascript:alert(1)');
        out.openFile = call('open', 'file:///etc/passwd');
        out.openInvalid = call('open', '');
        out.calls = calls.slice();
        window.open = () => { throw new DOMException('blocked', 'SecurityError'); };
        out.openSecurity = call('open', 'https://nv.dev');
        window.open = () => { throw new Error('boom'); };
        out.openThrows = call('open', 'https://nv.dev');
        window.open = undefined;
        out.openMissing = call('open', 'https://nv.dev');
        out.canMissing = can('https://nv.dev');
      } finally {
        window.open = realOpen;
      }
      out.canRestored = can('https://nv.dev');
      const n = 5000;
      const t0 = performance.now();
      for (let i = 0; i < n; i++) can('https://nv.dev/docs');
      out.canUs = ((performance.now() - t0) * 1000) / n;
      const t1 = performance.now();
      for (let i = 0; i < n; i++) can('javascript:alert(1)');
      out.deniedUs = ((performance.now() - t1) * 1000) / n;
      return out;
    })()`
  );
  const expect = (cond, what) => {
    if (!cond) throw new Error(`Linking E2E: ${what}: ${JSON.stringify(r)}`);
  };
  expect(r.takeAfterBind === null, "Studio drains the launch URL on bind");
  expect(r.reinstall === true, "reinstall succeeds");
  expect(r.takeReplay === r.boot && r.boot.length > 0, "a fresh host offers the boot URL");
  expect(r.takeAgain === null, "the launch URL is offered once per host");
  const c = r.can;
  expect(c.https && c.upper && c.mailto && c.tel, "allowlisted schemes are openable");
  expect(!c.noAuthority && !c.js && !c.data && !c.file && !c.custom, "non-external URLs are not openable");
  expect(c.blank === INVALID_ARG && c.spaced === INVALID_ARG, "malformed URLs are InvalidArg");
  expect(r.openOk === true, "open of an https URL succeeds");
  expect(
    r.calls.length === 1 &&
      r.calls[0][0] === "https://nv.dev/docs?q=1" &&
      r.calls[0][1] === "_blank" &&
      r.calls[0][2] === "noopener,noreferrer",
    "window.open gets the trimmed URL, _blank, noopener,noreferrer"
  );
  expect(
    r.openJs === INVALID_ARG && r.openFile === INVALID_ARG && r.openInvalid === INVALID_ARG,
    "dangerous / empty URLs are InvalidArg and never reach window.open"
  );
  expect(r.openSecurity === PERMISSION_DENIED, "a SecurityError from window.open is PermissionDenied");
  expect(r.openThrows === UNSUPPORTED, "any other window.open error is Unsupported");
  expect(r.openMissing === UNSUPPORTED && r.canMissing === false, "missing window.open is Unsupported / not openable");
  expect(r.canRestored === true, "restored window.open is openable again");
  console.log(
    `    PASS linking: launch URL once per host, policy, window.open args, Unsupported paths; ` +
      `can_open_url ${r.canUs.toFixed(2)} us/call (allowed), ${r.deniedUs.toFixed(2)} us/call (denied, no JS call)`
  );
}

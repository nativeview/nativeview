/**
 * Live headless-Chrome CDP E2E suite for `packages/modules/native-component/web`:
 * Custom Element realization, `NvBinValue` props delivery + update delta (same element reused),
 * `nv-native-component` custom event bridging + stopPropagation across nested components,
 * component rename realization, and unregistered placeholder rendering.
 */

import assert from "node:assert/strict";
import { decodeJsValue, encodeJsValue } from "../../../packages/core/host-ts/src/js_value.ts";

const MOUNT_ID = "nv-native-component-root";

export async function runNativeComponentWebSuite({ cdp, evalJs }) {
  console.log("==> Running Web NativeComponent E2E Suite...");

  try {
    const setup = await evalJs(
      cdp,
      `(() => {
        if (!customElements.get('nv-test-dial')) {
          class NvTestDial extends HTMLElement {
            constructor() {
              super();
              this._propsLog = [];
            }
            set nvProps(v) {
              this._propsLog.push(Array.from(v));
            }
            get propsLog() {
              return this._propsLog;
            }
          }
          customElements.define('nv-test-dial', NvTestDial);
        }
        if (!customElements.get('nv-test-box')) {
          class NvTestBox extends HTMLElement {
            constructor() {
              super();
              this._propsLog = [];
            }
            set nvProps(v) {
              this._propsLog.push(Array.from(v));
            }
          }
          customElements.define('nv-test-box', NvTestBox);
        }
        if (window.__nvNcProbe) {
          try { window.__nvNcProbe.destroy(); window.__nvNcProbe.free(); } catch {}
          window.__nvNcProbe = null;
        }
        document.getElementById(${JSON.stringify(MOUNT_ID)})?.remove();
        const root = document.createElement('div');
        root.id = ${JSON.stringify(MOUNT_ID)};
        root.style.cssText = 'position:fixed;left:0;top:0;width:400px;height:240px;z-index:2147483647;background:#fff;';
        document.body.appendChild(root);
        const probe = new window.__nvWasmMod.NvNativeComponentWebProbe(${JSON.stringify(MOUNT_ID)});
        window.__nvNcProbe = probe;
        const dialId = probe.dial_node_id();
        const missingId = probe.missing_node_id();
        const outerId = probe.outer_node_id();
        const innerId = probe.inner_node_id();
        const dialEl = root.querySelector('[data-nv-id="' + dialId + '"]');
        const missingEl = root.querySelector('[data-nv-id="' + missingId + '"]');
        window.__nvNcInitialDialEl = dialEl;
        return {
          dialId,
          missingId,
          outerId,
          innerId,
          dialTag: dialEl?.tagName?.toLowerCase() ?? null,
          dialComponent: dialEl?.getAttribute('data-nv-component') ?? null,
          dialUnregistered: dialEl?.hasAttribute('data-nv-unregistered') ?? null,
          dialPropsLog: dialEl?.propsLog ?? null,
          missingTag: missingEl?.tagName?.toLowerCase() ?? null,
          missingComponent: missingEl?.getAttribute('data-nv-component') ?? null,
          missingUnregistered: missingEl?.hasAttribute('data-nv-unregistered') ?? null,
          missingText: missingEl?.textContent ?? null,
          missingStyle: missingEl?.getAttribute('style') ?? '',
        };
      })()`
    );

    assert.equal(setup.dialTag, "nv-test-dial", "registered component must realize as Custom Element");
    assert.equal(setup.dialComponent, "TestDial");
    assert.equal(setup.dialUnregistered, false);
    assert.equal(setup.dialPropsLog.length, 1, "initial nvProps must be delivered once");
    assert.deepEqual(
      decodeJsValue(Uint8Array.from(setup.dialPropsLog[0])),
      { value: 42, label: "Volume", enabled: true },
      "initial NvBinValue props map must decode cleanly"
    );

    assert.equal(setup.missingTag, "div", "unregistered component must realize as placeholder div");
    assert.equal(setup.missingComponent, "MissingWidget");
    assert.equal(setup.missingUnregistered, true);
    assert.equal(setup.missingText, "Unregistered native component: MissingWidget");
    assert.match(setup.missingStyle, /border:1px dashed rgba\(/, "placeholder must carry inline dashed border CSS");

    // Prop update delta reuses the same Custom Element instance and re-runs the nvProps setter.
    const updated = await evalJs(
      cdp,
      `(() => {
        window.__nvNcProbe.update_dial_props(99n, 'Gain', false);
        const root = document.getElementById(${JSON.stringify(MOUNT_ID)});
        const dialEl = root.querySelector('[data-nv-id="' + window.__nvNcProbe.dial_node_id() + '"]');
        return {
          sameElement: dialEl === window.__nvNcInitialDialEl,
          propsLog: dialEl?.propsLog ?? null,
        };
      })()`
    );
    assert.equal(updated.sameElement, true, "prop update must reuse the mounted Custom Element");
    assert.equal(updated.propsLog.length, 2, "prop update must invoke nvProps setter");
    assert.deepEqual(
      decodeJsValue(Uint8Array.from(updated.propsLog[1])),
      { value: 99, label: "Gain", enabled: false }
    );

    // CustomEvent('nv-native-component') bridges to a non-bubbling custom event with NvBinValue payload,
    // and nested components stop propagation so outer components do not double-report it.
    const payloadBytes = Array.from(encodeJsValue({ delta: 5, source: "wheel" }));
    const events = await evalJs(
      cdp,
      `(() => {
        const root = document.getElementById(${JSON.stringify(MOUNT_ID)});
        const dialEl = root.querySelector('[data-nv-id="' + window.__nvNcProbe.dial_node_id() + '"]');
        const innerEl = root.querySelector('[data-nv-id="' + window.__nvNcProbe.inner_node_id() + '"]');
        const payload = new Uint8Array(${JSON.stringify(payloadBytes)});
        dialEl.dispatchEvent(new CustomEvent('nv-native-component', {
          bubbles: true,
          detail: { name: 'onChange', data: payload },
        }));
        innerEl.dispatchEvent(new CustomEvent('nv-native-component', {
          bubbles: true,
          detail: { name: 'onInnerTap', data: new Uint8Array([7, 9]) },
        }));
        return window.__nvNcProbe.take_custom_events().map(([node, name, data, bubbles]) => ({
          node,
          name,
          data: Array.from(data),
          bubbles,
        }));
      })()`
    );
    assert.equal(events.length, 2, "nested component event must stopPropagation and not duplicate on outer");
    assert.equal(events[0].node, setup.dialId);
    assert.equal(events[0].name, "onChange");
    assert.equal(events[0].bubbles, false);
    assert.deepEqual(decodeJsValue(Uint8Array.from(events[0].data)), { delta: 5, source: "wheel" });
    assert.equal(events[1].node, setup.innerId);
    assert.equal(events[1].name, "onInnerTap");
    assert.equal(events[1].bubbles, false);
    assert.deepEqual(events[1].data, [7, 9]);

    // Component rename transitions between registered Custom Element and unregistered placeholder.
    const renamed = await evalJs(
      cdp,
      `(() => {
        const root = document.getElementById(${JSON.stringify(MOUNT_ID)});
        window.__nvNcProbe.rename_dial('UnknownNow');
        const placeholder = root.querySelector('[data-nv-id="' + window.__nvNcProbe.dial_node_id() + '"]');
        const mid = {
          tag: placeholder?.tagName?.toLowerCase() ?? null,
          component: placeholder?.getAttribute('data-nv-component') ?? null,
          unregistered: placeholder?.hasAttribute('data-nv-unregistered') ?? null,
          text: placeholder?.textContent ?? null,
        };
        window.__nvNcProbe.rename_dial('TestDial');
        const restored = root.querySelector('[data-nv-id="' + window.__nvNcProbe.dial_node_id() + '"]');
        return {
          mid,
          restored: {
            tag: restored?.tagName?.toLowerCase() ?? null,
            component: restored?.getAttribute('data-nv-component') ?? null,
            unregistered: restored?.hasAttribute('data-nv-unregistered') ?? null,
            recreated: restored !== window.__nvNcInitialDialEl,
            propsLog: restored?.propsLog ?? null,
          },
        };
      })()`
    );
    assert.equal(renamed.mid.tag, "div");
    assert.equal(renamed.mid.component, "UnknownNow");
    assert.equal(renamed.mid.unregistered, true);
    assert.equal(renamed.mid.text, "Unregistered native component: UnknownNow");
    assert.equal(renamed.restored.tag, "nv-test-dial");
    assert.equal(renamed.restored.component, "TestDial");
    assert.equal(renamed.restored.unregistered, false);
    assert.equal(renamed.restored.recreated, true);
    assert.equal(renamed.restored.propsLog.length, 1);
    assert.deepEqual(
      decodeJsValue(Uint8Array.from(renamed.restored.propsLog[0])),
      { value: 99, label: "Gain", enabled: false },
      "recreated element must receive the current NvBinValue props"
    );

    console.log("==> Web NativeComponent E2E Suite PASSED.");
  } finally {
    await evalJs(
      cdp,
      `(() => {
        if (window.__nvNcProbe) {
          try { window.__nvNcProbe.destroy(); window.__nvNcProbe.free(); } catch {}
          window.__nvNcProbe = null;
        }
        window.__nvNcInitialDialEl = null;
        document.getElementById(${JSON.stringify(MOUNT_ID)})?.remove();
      })()`
    );
  }
}

/**
 * Live headless-Chrome CDP E2E suite for `packages/modules/native-component/web`:
 * Custom Element realization, `NvBinValue` props delivery + update delta (same element reused),
 * `nv-native-component` custom event bridging + stopPropagation across nested components,
 * component rename realization, and unregistered placeholder rendering.
 */

import assert from "node:assert/strict";
import { decodeJsValue, encodeJsValue } from "../../../../packages/core/host-ts/src/codec/js_value.ts";

const MOUNT_ID = "nv-native-component-root";

export async function runNativeComponentWebSuite({ cdp, evalJs }) {
  console.log("==> Running Web NativeComponent E2E Suite...");

  try {
    const setup = await evalJs(
      cdp,
      `(() => {
        window.__nvNativeCompDisconnected = 0;
        if (!customElements.get('nv-test-dial')) {
          class NvTestDial extends HTMLElement {
            constructor() {
              super();
              this._propsLog = [];
            }
            disconnectedCallback() {
              window.__nvNativeCompDisconnected = (window.__nvNativeCompDisconnected || 0) + 1;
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
        if (window.__nvNativeCompProbe) {
          try { window.__nvNativeCompProbe.destroy(); window.__nvNativeCompProbe.free(); } catch {}
          window.__nvNativeCompProbe = null;
        }
        document.getElementById(${JSON.stringify(MOUNT_ID)})?.remove();
        const root = document.createElement('div');
        root.id = ${JSON.stringify(MOUNT_ID)};
        root.style.cssText = 'position:fixed;left:0;top:0;width:400px;height:240px;z-index:2147483647;background:#fff;';
        document.body.appendChild(root);
        const probe = new window.__nvWasmMod.NvNativeComponentWebProbe(${JSON.stringify(MOUNT_ID)});
        window.__nvNativeCompProbe = probe;
        const dialId = probe.dial_node_id();
        const missingId = probe.missing_node_id();
        const outerId = probe.outer_node_id();
        const innerId = probe.inner_node_id();
        const dialEl = root.querySelector('[data-nv-id="' + dialId + '"]');
        const missingEl = root.querySelector('[data-nv-id="' + missingId + '"]');
        window.__nvNativeCompInitialDialEl = dialEl;
        return {
          dialId,
          missingId,
          outerId,
          innerId,
          dialTag: dialEl?.tagName?.toLowerCase() ?? null,
          dialComponent: dialEl?.getAttribute('data-nv-component') ?? null,
          dialUnregistered: dialEl?.hasAttribute('data-nv-unregistered') ?? null,
          dialStyle: dialEl?.getAttribute('style') ?? '',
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
    assert.doesNotMatch(setup.dialStyle, /border:1px dashed/, "registered component must not carry placeholder CSS");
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
        window.__nvNativeCompProbe.update_dial_props(99n, 'Gain', false);
        const root = document.getElementById(${JSON.stringify(MOUNT_ID)});
        const dialEl = root.querySelector('[data-nv-id="' + window.__nvNativeCompProbe.dial_node_id() + '"]');
        return {
          sameElement: dialEl === window.__nvNativeCompInitialDialEl,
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

    // CustomEvent('nv-native-component') bridges to a non-bubbling custom event with NvBinValue payload:
    // - stopPropagation prevents bridged events from escaping past the mount root to document.body;
    // - nested inner component events report only innerId (not outerId), while direct outerEl events report outerId;
    // - events from non-component elements are ignored by WebBackend and still bubble to document.body.
    const payloadBytes = Array.from(encodeJsValue({ delta: 5, source: "wheel" }));
    const eventCheck = await evalJs(
      cdp,
      `(() => {
        const root = document.getElementById(${JSON.stringify(MOUNT_ID)});
        const dialEl = root.querySelector('[data-nv-id="' + window.__nvNativeCompProbe.dial_node_id() + '"]');
        const outerEl = root.querySelector('[data-nv-id="' + window.__nvNativeCompProbe.outer_node_id() + '"]');
        const innerEl = root.querySelector('[data-nv-id="' + window.__nvNativeCompProbe.inner_node_id() + '"]');
        const payload = new Uint8Array(${JSON.stringify(payloadBytes)});
        const bodySeen = [];
        const onBody = (ev) => bodySeen.push(ev.detail?.name ?? null);
        document.body.addEventListener('nv-native-component', onBody);
        try {
          dialEl.dispatchEvent(new CustomEvent('nv-native-component', {
            bubbles: true,
            detail: { name: 'onChange', data: payload },
          }));
          innerEl.dispatchEvent(new CustomEvent('nv-native-component', {
            bubbles: true,
            detail: { name: 'onInnerTap', data: new Uint8Array([7, 9]) },
          }));
          outerEl.dispatchEvent(new CustomEvent('nv-native-component', {
            bubbles: true,
            detail: { name: 'onOuterTap', data: new Uint8Array([3]) },
          }));
          const nonComp = document.createElement('span');
          root.appendChild(nonComp);
          nonComp.dispatchEvent(new CustomEvent('nv-native-component', {
            bubbles: true,
            detail: { name: 'onIgnored', data: new Uint8Array([1]) },
          }));
          nonComp.remove();
        } finally {
          document.body.removeEventListener('nv-native-component', onBody);
        }
        return {
          bodySeen,
          events: window.__nvNativeCompProbe.take_custom_events().map(([node, name, data, bubbles]) => ({
            node,
            name,
            data: Array.from(data),
            bubbles,
          })),
        };
      })()`
    );
    assert.deepEqual(
      eventCheck.bodySeen,
      ["onIgnored"],
      "stopPropagation must halt bridged component events at the mount root while non-component events still bubble"
    );
    const events = eventCheck.events;
    assert.equal(events.length, 3, "dial, inner (not duplicated on outer), and direct outer events must be bridged");
    assert.equal(events[0].node, setup.dialId);
    assert.equal(events[0].name, "onChange");
    assert.equal(events[0].bubbles, false);
    assert.deepEqual(decodeJsValue(Uint8Array.from(events[0].data)), { delta: 5, source: "wheel" });
    assert.equal(events[1].node, setup.innerId);
    assert.equal(events[1].name, "onInnerTap");
    assert.equal(events[1].bubbles, false);
    assert.deepEqual(events[1].data, [7, 9]);
    assert.equal(events[2].node, setup.outerId);
    assert.equal(events[2].name, "onOuterTap");
    assert.equal(events[2].bubbles, false);
    assert.deepEqual(events[2].data, [3]);

    // Clearing props back to None reuses the element and delivers an empty Uint8Array to nvProps.
    const cleared = await evalJs(
      cdp,
      `(() => {
        window.__nvNativeCompProbe.clear_dial_props();
        const root = document.getElementById(${JSON.stringify(MOUNT_ID)});
        const dialEl = root.querySelector('[data-nv-id="' + window.__nvNativeCompProbe.dial_node_id() + '"]');
        return {
          sameElement: dialEl === window.__nvNativeCompInitialDialEl,
          propsLog: dialEl?.propsLog ?? null,
        };
      })()`
    );
    assert.equal(cleared.sameElement, true, "clearing props must reuse the mounted Custom Element");
    assert.equal(cleared.propsLog.length, 3);
    assert.deepEqual(cleared.propsLog[2], [], "clearing props to None must pass empty Uint8Array");

    // Restore non-empty props before rename so recreated element verifies prop redelivery.
    await evalJs(cdp, `window.__nvNativeCompProbe.update_dial_props(99n, 'Gain', false)`);

    // Component rename transitions between registered Custom Element and unregistered placeholder,
    // adding/removing placeholder CSS and invoking disconnectedCallback on replacement.
    const renamed = await evalJs(
      cdp,
      `(() => {
        const root = document.getElementById(${JSON.stringify(MOUNT_ID)});
        window.__nvNativeCompProbe.rename_dial('UnknownNow');
        const placeholder = root.querySelector('[data-nv-id="' + window.__nvNativeCompProbe.dial_node_id() + '"]');
        const mid = {
          tag: placeholder?.tagName?.toLowerCase() ?? null,
          component: placeholder?.getAttribute('data-nv-component') ?? null,
          unregistered: placeholder?.hasAttribute('data-nv-unregistered') ?? null,
          text: placeholder?.textContent ?? null,
          style: placeholder?.getAttribute('style') ?? '',
          disconnected: window.__nvNativeCompDisconnected,
        };
        window.__nvNativeCompProbe.rename_dial('TestDial');
        const restored = root.querySelector('[data-nv-id="' + window.__nvNativeCompProbe.dial_node_id() + '"]');
        return {
          mid,
          restored: {
            tag: restored?.tagName?.toLowerCase() ?? null,
            component: restored?.getAttribute('data-nv-component') ?? null,
            unregistered: restored?.hasAttribute('data-nv-unregistered') ?? null,
            style: restored?.getAttribute('style') ?? '',
            recreated: restored !== window.__nvNativeCompInitialDialEl,
            propsLog: restored?.propsLog ?? null,
          },
        };
      })()`
    );
    assert.equal(renamed.mid.tag, "div");
    assert.equal(renamed.mid.component, "UnknownNow");
    assert.equal(renamed.mid.unregistered, true);
    assert.equal(renamed.mid.text, "Unregistered native component: UnknownNow");
    assert.match(renamed.mid.style, /border:1px dashed rgba\(/, "placeholder rename must apply placeholder CSS");
    assert.equal(renamed.mid.disconnected, 1, "replacing Custom Element with placeholder must fire disconnectedCallback");
    assert.equal(renamed.restored.tag, "nv-test-dial");
    assert.equal(renamed.restored.component, "TestDial");
    assert.equal(renamed.restored.unregistered, false);
    assert.doesNotMatch(renamed.restored.style, /border:1px dashed/, "renaming back must clear placeholder CSS");
    assert.equal(renamed.restored.recreated, true);
    assert.equal(renamed.restored.propsLog.length, 1);
    assert.deepEqual(
      decodeJsValue(Uint8Array.from(renamed.restored.propsLog[0])),
      { value: 99, label: "Gain", enabled: false },
      "recreated element must receive the current NvBinValue props"
    );

    // Removing the node unmounts the Custom Element and triggers disconnectedCallback.
    const removed = await evalJs(
      cdp,
      `(() => {
        const root = document.getElementById(${JSON.stringify(MOUNT_ID)});
        window.__nvNativeCompProbe.remove_dial();
        return {
          stillPresent: Boolean(root.querySelector('[data-nv-id="' + window.__nvNativeCompProbe.dial_node_id() + '"]')),
          disconnected: window.__nvNativeCompDisconnected,
        };
      })()`
    );
    assert.equal(removed.stillPresent, false, "removed node must be detached from the DOM");
    assert.equal(removed.disconnected, 2, "removing mounted Custom Element must fire disconnectedCallback");

    console.log("==> Web NativeComponent E2E Suite PASSED.");
  } finally {
    await evalJs(
      cdp,
      `(() => {
        if (window.__nvNativeCompProbe) {
          try { window.__nvNativeCompProbe.destroy(); window.__nvNativeCompProbe.free(); } catch {}
          window.__nvNativeCompProbe = null;
        }
        window.__nvNativeCompInitialDialEl = null;
        document.getElementById(${JSON.stringify(MOUNT_ID)})?.remove();
      })()`
    );
  }
}

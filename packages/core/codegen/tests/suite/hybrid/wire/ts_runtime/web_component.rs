use super::*;

#[test]
fn real_node_and_tsc_verify_web_component_53_bit_safe_codec() {
    if !common::require_tool("node") {
        return;
    }

    let dir = temp_test_dir("web_component_53bit");
    let hook = common::ts::prepare_offline_host_ts_pkg(&dir);
    std::fs::write(dir.join("package.json"), r#"{"type": "module"}"#).expect("write package.json");

    let file = parse_hybrid_rust_spec(
        r#"
#[nativeview_hybrid_spec]
pub mod ledger {
    #[nv_hybrid_enum]
    #[repr(u32)]
    pub enum LedgerMode {
        Live = 0,
        Replay = 1,
    }

    #[nv_hybrid_struct]
    pub struct LedgerMeta {
        pub tag: Option<String>,
        pub color_rgba: u32,
    }

    #[nv_hybrid_view(name = "LedgerWidget")]
    pub trait LedgerWidgetSpec {
        #[prop(default = "Ledger")]
        fn title(&self) -> String;
        #[prop(default = 1)]
        fn scale(&self) -> f64;
        #[prop(default = 7)]
        fn batch_size(&self) -> i32;
        #[prop(default = 0xFF112233)]
        fn accent_rgba(&self) -> u32;
        #[prop(default = LedgerMode::Live)]
        fn mode(&self) -> LedgerMode;
        #[prop(default = 3)]
        fn opt_count(&self) -> Option<i32>;
        #[prop(default = 9223372036854775807)]
        fn max_tx_id(&self) -> i64;
        #[prop(default = true)]
        fn enabled(&self) -> bool;
        #[prop(default = None)]
        fn note(&self) -> Option<String>;
        #[prop]
        fn subtitle(&self) -> Option<String>;
        #[prop]
        fn tags(&self) -> Vec<String>;
        #[prop]
        fn raw_key(&self) -> Vec<u8>;
        #[prop]
        fn meta(&self) -> LedgerMeta;

        #[event]
        fn on_ledger_tick(
            &self,
            tx_id: i64,
            u64_id: u64,
            color_rgba: u32,
            amount: f64,
            note: Option<String>,
            raw: Vec<u8>,
        );
    }
}
"#,
    )
    .expect("parse ledger spec");

    let out = export_web_component(&file, &file.views[0]).expect("export_web_component");
    std::fs::write(dir.join(&out.element_js.relative_path), &out.element_js.content)
        .expect("write web component js");
    std::fs::write(dir.join(&out.types_dts.relative_path), &out.types_dts.content)
        .expect("write web component dts");
    std::fs::write(dir.join(&out.react_tsx.relative_path), &out.react_tsx.content)
        .expect("write web component react tsx");

    // Verify generated `.d.ts` + `.generated.tsx` type-check cleanly under
    // exactOptionalPropertyTypes + verbatimModuleSyntax + erasableSyntaxOnly!
    std::fs::write(
        dir.join("react_ambient.d.ts"),
        r#"
declare module 'react' {
  export interface CSSProperties { [key: string]: string | number | undefined; }
  export interface RefObject<T> { current: T; }
  export type ForwardedRef<T> = ((instance: T | null) => void) | RefObject<T | null> | null;
  export function useRef<T>(initialValue: T): RefObject<T>;
  export function useEffect(effect: () => void | (() => void), deps?: readonly unknown[]): void;
  export function useImperativeHandle<T>(ref: ForwardedRef<T>, init: () => T, deps?: readonly unknown[]): void;
  export function forwardRef<T, P>(render: (props: P, ref: ForwardedRef<T>) => unknown): (props: P & { ref?: ForwardedRef<T> }) => unknown;
  export function createElement(type: string, props?: Record<string, unknown> | null): unknown;
}
"#,
    )
    .expect("write react ambient d.ts");
    std::fs::write(
        dir.join("check_dts.ts"),
        r#"
import type {
  LedgerWidgetElement,
  LedgerWidgetEventMap,
  LedgerWidgetProps,
} from './nv-ledger-widget.generated.d.ts';

export type TickDetail = LedgerWidgetEventMap['ledger-tick'];
export function checkProps(el: LedgerWidgetElement): LedgerWidgetProps {
  const s: string = el.title;
  const sc: number = el.scale;
  const en: boolean = el.enabled;
  const n: string | null | undefined = el.note;
  const sub: string | null | undefined = el.subtitle;
  const tag: string | null | undefined = el.meta.tag;
  el.subtitle = undefined;
  el.note = null;
  el.applyPropsBatch({ optCount: null, batchSize: 12, accentRgba: 0xff112233 });
  return {
    title: s,
    scale: sc,
    enabled: en,
    note: n,
    subtitle: sub,
    tags: el.tags,
    rawKey: el.rawKey,
    meta: { tag, colorRgba: el.meta.colorRgba },
  };
}
"#,
    )
    .expect("write check_dts.ts");
    let tsconfig = dir.join("tsconfig.json");
    std::fs::write(
        &tsconfig,
        r#"{
  "compilerOptions": {
    "target": "ES2022",
    "module": "NodeNext",
    "moduleResolution": "NodeNext",
    "jsx": "react-jsx",
    "lib": ["ES2024", "DOM"],
    "types": [],
    "strict": true,
    "noEmit": true,
    "exactOptionalPropertyTypes": true,
    "verbatimModuleSyntax": true,
    "erasableSyntaxOnly": true,
    "skipLibCheck": false
  },
  "include": [
    "./react_ambient.d.ts",
    "./check_dts.ts",
    "./nv-ledger-widget.generated.d.ts",
    "./LedgerWidget.generated.tsx"
  ]
}"#,
    )
    .expect("write web component tsconfig");
    common::ts::run_tsc_no_emit(&tsconfig);

    // Execute generated `.generated.js` under Node with a minimal DOM shim and assert Light DOM + 64-bit exactness!
    let runner = dir.join("run_web_component.mjs");
    std::fs::write(
        &runner,
        r#"
import assert from 'node:assert/strict';
import { BinCodecError, BinWriter, decodeJsValue } from '@nativeview/host';

const registry = new Map();
const dispatched = [];

globalThis.document = {
  createElement: () => ({
    id: '',
    style: {},
    parentNode: null,
    cleared: 0,
    replaceChildren() { this.cleared++; },
  }),
};
globalThis.CustomEvent = class CustomEvent {
  constructor(type, init = {}) {
    this.type = type;
    this.detail = init.detail;
    this.bubbles = Boolean(init.bubbles);
    this.composed = Boolean(init.composed);
  }
};
globalThis.HTMLElement = class HTMLElement {
  constructor() {
    this.style = {};
    this.children = [];
    this.isConnected = true;
  }
  attachShadow() {
    throw new Error('Light DOM component must not call attachShadow');
  }
  appendChild(child) {
    child.parentNode = this;
    this.children.push(child);
    return child;
  }
  getAttribute() {
    return null;
  }
  dispatchEvent(ev) {
    dispatched.push(ev);
    return true;
  }
};
globalThis.customElements = {
  get: (name) => registry.get(name),
  define: (name, cls) => registry.set(name, cls),
};

const { LedgerWidgetElement } = await import('./nv-ledger-widget.generated.js');
assert.equal(registry.get('nv-ledger-widget'), LedgerWidgetElement);

const el = new LedgerWidgetElement();
el.meta = { tag: 'live', colorRgba: 0xFF112233 };
el.tags = ['alpha', 'beta'];
el.rawKey = Uint8Array.of(9, 8, 7);
let lastPropsBin = null;
el._surface = {
  freed: 0,
  set_props_binary(bytes) {
    lastPropsBin = bytes;
  },
  free() { this.freed++; },
};
el._syncProps();
assert.ok(lastPropsBin instanceof Uint8Array);
const decodedProps = decodeJsValue(lastPropsBin);
assert.equal(decodedProps.title, 'Ledger');
assert.equal(typeof decodedProps.scale, 'number');
assert.equal(decodedProps.scale, 1);
assert.equal(decodedProps.batch_size, 7);
assert.equal(decodedProps.accent_rgba, 0xFF112233);
assert.equal(decodedProps.mode, 0);
assert.equal(decodedProps.opt_count, 3);
assert.equal(decodedProps.max_tx_id, 9223372036854775807n);
assert.equal(decodedProps.note, null);
assert.deepEqual(decodedProps.tags, ['alpha', 'beta']);
assert.deepEqual(decodedProps.raw_key, Uint8Array.of(9, 8, 7));
assert.deepEqual(decodedProps.meta, { tag: 'live', color_rgba: 0xFF112233 });

// Resetting Optional<i32> with non-None default (`3`) to `null` via applyPropsBatch emits null!
el.applyPropsBatch({ optCount: null, batchSize: 42, mode: 1 });
const resetProps = decodeJsValue(lastPropsBin);
assert.equal(resetProps.opt_count, null);
assert.equal(resetProps.batch_size, 42);
assert.equal(resetProps.mode, 1);

// StrictMode double-mount / disconnect frees surface and clears Light DOM mount root
el._mountRoot = globalThis.document.createElement('div');
el.disconnectedCallback();
assert.equal(el._surface, null);
assert.equal(el._mountRoot.cleared, 1);

// Removing a defaulted attribute restores its default instead of `undefined`
el.attributeChangedCallback('title', 'Ledger', 'Custom');
assert.equal(el.title, 'Custom');
el.attributeChangedCallback('title', 'Custom', null);
assert.equal(el.title, 'Ledger');
el.attributeChangedCallback('scale', '1', '2.5');
assert.equal(el.scale, 2.5);
el.attributeChangedCallback('scale', '2.5', null);
assert.equal(el.scale, 1.0);
// Removing a `Bool` attribute with `default = true` intentionally restores `true`
assert.equal(el.enabled, true);
el.attributeChangedCallback('enabled', null, 'false');
assert.equal(el.enabled, false);
el.attributeChangedCallback('enabled', 'false', null);
assert.equal(el.enabled, true);
// Removing a non-defaulted optional attribute sets `undefined`
el.attributeChangedCallback('subtitle', null, 'sub');
assert.equal(el.subtitle, 'sub');
el.attributeChangedCallback('subtitle', 'sub', null);
assert.equal(el.subtitle, undefined);

// Verify native event decoding preserves signed i64, unsigned u64 (>= 2^63), and u32 (>= 2^31)!
const w = new BinWriter();
const m = w.beginMap(6);
w.writeMapKey('tx_id');
w.writeI64(2n ** 63n - 1n);
w.writeMapKey('u64_id');
w.writeI64(-1n);
w.writeMapKey('color_rgba');
w.writeI64(BigInt(0xFF112233));
w.writeMapKey('amount');
w.writeF64(-0);
w.writeMapKey('note');
w.writeStr('🚀');
w.writeMapKey('raw');
w.writeBytes(Uint8Array.of(1, 2, 3));
w.end(m);
el._dispatchNativeEvent('on_ledger_tick', w.toBytes());
assert.equal(dispatched.length, 1);
const ev = dispatched[0];
assert.equal(ev.type, 'ledger-tick');
assert.equal(typeof ev.detail.txId, 'bigint');
assert.equal(ev.detail.txId, 2n ** 63n - 1n);
assert.equal(ev.detail.u64Id, 0xFFFF_FFFF_FFFF_FFFFn);
assert.equal(ev.detail.colorRgba, 0xFF112233);
assert.ok(Object.is(ev.detail.amount, -0));
assert.equal(ev.detail.note, '🚀');
assert.deepEqual(ev.detail.raw, Uint8Array.of(1, 2, 3));

// Malformed trailing-bytes event payload must throw BinCodecError instead of silently decoding
const validBytes = w.toBytes();
const badBytes = new Uint8Array(validBytes.length + 1);
badBytes.set(validBytes);
assert.throws(
  () => el._dispatchNativeEvent('on_ledger_tick', badBytes),
  (e) => e instanceof BinCodecError && e.kind === 'trailingBytes',
);
"#,
    )
    .expect("write run_web_component.mjs");

    common::ts::run_node(&hook, &runner);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn real_tsc_verifies_rn_and_nitro_ui_generated_typescript() {
    let dir = temp_test_dir("rn_nitro_tsc");
    let file = parse_hybrid_rust_spec(
        r#"
#[nativeview_hybrid_spec(namespace = "io.github.nativeview.demo")]
pub mod counter_demo {
    #[nv_hybrid_enum]
    #[repr(i32)]
    pub enum CounterTheme {
        Light = 0,
        Dark = 1,
    }

    #[nv_hybrid_struct]
    pub struct CounterBadge {
        pub label: String,
        pub priority: Option<i32>,
    }

    #[nv_hybrid_view(name = "CounterCard")]
    pub trait CounterCardSpec {
        #[prop(default = 0)]
        fn count(&self) -> i32;
        #[prop(default = "Counter")]
        fn title(&self) -> String;
        #[prop(default = CounterTheme::Light)]
        fn theme(&self) -> CounterTheme;
        #[prop]
        fn badge(&self) -> CounterBadge;

        #[event]
        fn on_count_change(&self, count: i32);
        #[event]
        fn on_reset(&self);

        #[method]
        fn set_count(&self, value: i32);
    }
}
"#,
    )
    .expect("parse counter demo spec");

    let rn = export_rn(&file, &file.views[0]).expect("export_rn");
    let rn_dir = dir.join("rn");
    std::fs::create_dir_all(&rn_dir).expect("mkdir rn");
    std::fs::write(
        rn_dir.join(&rn.native_component_ts.relative_path),
        &rn.native_component_ts.content,
    )
    .expect("write rn ts");
    std::fs::write(
        rn_dir.join("ambient.d.ts"),
        r#"
declare module 'react' {
  export type ComponentRef<T> = T;
}
declare module 'react-native' {
  export interface ViewProps { style?: unknown; }
  export type HostComponent<P> = { readonly _props?: P };
  export namespace CodegenTypes {
    export type Int32 = number;
    export type Float = number;
    export type Double = number;
    export type UnsafeMixed = unknown;
    export type WithDefault<T, _V> = T | null | undefined;
    export type DirectEventHandler<T> = ((ev: { nativeEvent: T }) => void) | undefined;
  }
  export function codegenNativeComponent<P>(name: string): HostComponent<P>;
  export function codegenNativeCommands<T>(options: { supportedCommands: readonly (keyof T)[] }): T;
}
"#,
    )
    .expect("write rn ambient");
    let rn_tsconfig = rn_dir.join("tsconfig.json");
    std::fs::write(
        &rn_tsconfig,
        r#"{
  "compilerOptions": {
    "target": "ES2022",
    "module": "ESNext",
    "moduleResolution": "Bundler",
    "lib": ["ES2024"],
    "types": [],
    "strict": true,
    "noEmit": true,
    "skipLibCheck": false
  },
  "include": ["./ambient.d.ts", "./CounterCardNativeComponent.generated.ts"]
}"#,
    )
    .expect("write rn tsconfig");
    common::ts::run_tsc_no_emit(&rn_tsconfig);

    let nitro = export_nitro_ui(&file, &file.views[0]).expect("export_nitro_ui");
    let nitro_dir = dir.join("nitro");
    for f in [&nitro.nitro_spec_ts, &nitro.view_ts] {
        let p = nitro_dir.join(&f.relative_path);
        std::fs::create_dir_all(p.parent().unwrap()).expect("mkdir nitro");
        std::fs::write(&p, &f.content).expect("write nitro ts");
    }
    std::fs::write(
        nitro_dir.join("ambient.d.ts"),
        r#"
declare module 'nitro-core' {
  export function iOS(config: Record<string, unknown>): ClassDecorator;
  export function Android(config: Record<string, unknown>): ClassDecorator;
}
declare module 'nitro-ui-renderer/hybrids' {
  export class View {}
}
declare module '#nitro/NativeCounterCard' {}
declare module 'nitro-ui-renderer' {
  export interface SharedViewProps { style?: unknown; }
  export interface ViewDefinitionMap {}
  export const viewPropsSetters: Record<string, unknown>;
  export function registerView<V>(
    name: string,
    factory: () => V,
    setters: Record<string, unknown>,
  ): string;
}
"#,
    )
    .expect("write nitro ambient");
    let nitro_tsconfig = nitro_dir.join("tsconfig.json");
    std::fs::write(
        &nitro_tsconfig,
        r#"{
  "compilerOptions": {
    "target": "ES2022",
    "module": "ESNext",
    "moduleResolution": "Bundler",
    "experimentalDecorators": true,
    "lib": ["ES2024"],
    "types": [],
    "strict": true,
    "exactOptionalPropertyTypes": true,
    "noEmit": true,
    "skipLibCheck": false
  },
  "include": ["./ambient.d.ts", "./src/**/*.ts"]
}"#,
    )
    .expect("write nitro tsconfig");
    common::ts::run_tsc_no_emit(&nitro_tsconfig);

    let _ = std::fs::remove_dir_all(&dir);
}

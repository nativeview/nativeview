/**
 * Zero-copy Node-API (`NAPI_VERSION 8`) transport adapter for Node, Bun, Deno, and Electron.
 *
 * Keeps `@nativeview/host` 100% browser-safe and zero-dependency: never statically imports `node:*`
 * built-ins; dynamically resolves `node:module` (`createRequire`) and `node:fs` via
 * `process.getBuiltinModule` (or `globalThis.require`) only when running inside a Node-API runtime.
 *
 * Ownership & copy contract:
 * - Requests borrow the caller's `Uint8Array` / `TypedArray` directly into native (0 copies).
 * - Sync replies `<= 4 KiB` use a stack buffer + single V8/JSC `ArrayBuffer` (0 copies on empty
 *   replies); replies `> 4 KiB` write directly into a V8/JSC `ArrayBuffer` (0 intermediate native
 *   buffers, 0 extra copies).
 * - Async completions & push events wrap `NvOwnedBuf` (`NvSharedBytes` / `Box<Vec<u8>>`) as
 *   zero-copy external `ArrayBuffer`s with a release finalizer (`napi_create_external_arraybuffer`).
 * - Under Electron's V8 memory sandbox (where external buffers are forbidden with
 *   `napi_no_external_buffers_allowed`), the addon falls back cleanly to a single documented copy
 *   into a sandbox-owned `ArrayBuffer`, immediately releases `NvOwnedBuf`, and increments
 *   `stats().forcedCopies`.
 */
import {
  RuntimeRouterTransport,
  type NvRouterCompleteFn,
  type NvRouterEventFn,
  type NvRouterInvokeResult,
  type NvRuntimeRouterBridge,
} from './router_transport.ts';
import { DirectError, ModStatus } from './direct_hybrid.ts';
import { NvServiceRegistry } from './service_registry.ts';
import type { NvServiceTransport } from './service_transport.ts';
import { getDefaultWasmRouter } from './wasm_router.ts';

/** Telemetry counters reported by the native Node-API addon. */
export interface NapiTransportStats {
  readonly externalBuffersCreated: number;
  readonly externalBuffersReleased: number;
  readonly forcedCopies: number;
  readonly syncBufferRetries: number;
}

/** Build metadata reported by the native Node-API addon. */
export interface NapiBuildInfo {
  readonly napiVersion: number;
  readonly abiVersion: number;
}

/** Opaque native external handles returned by `nv_host_napi.node`. */
export type NativeSessionExternal = object;
export type NativeModuleExternal = object;
export type NativeOsModulesExternal = object;

/** Raw function table exported by `nv_host_napi.node`. */
export interface NvNapiAddon {
  openRuntime(runtimePath: string, externalHandle?: bigint): NativeSessionExternal;
  disposeSession(session: NativeSessionExternal): void;
  invokeSync(
    session: NativeSessionExternal,
    ownerTag: bigint,
    serviceId: number,
    methodId: number,
    request: Uint8Array,
  ): Uint8Array;
  invokeHostService(
    session: NativeSessionExternal,
    ownerTag: bigint,
    serviceId: number,
    methodId: number,
    request: Uint8Array,
    outCap: number,
    onComplete?: NvRouterCompleteFn,
  ): NvRouterInvokeResult;
  cancelHostRequest(session: NativeSessionExternal, ownerTag: bigint, requestId: bigint): number;
  setHostEventCallback(session: NativeSessionExternal, cb: NvRouterEventFn | null): number;
  pushHostEvent(
    session: NativeSessionExternal,
    serviceId: number,
    eventId: number,
    payload: Uint8Array,
  ): number;
  directEventEmit(
    session: NativeSessionExternal,
    serviceId: number,
    eventId: number,
    flags: number,
    payload: Uint8Array,
  ): number;
  completeHostRequest(
    session: NativeSessionExternal,
    requestId: bigint,
    status: number,
    payload: Uint8Array,
  ): number;
  completeHostRequestOnWorker(
    session: NativeSessionExternal,
    requestId: bigint,
    status: number,
    payload: Uint8Array,
    delayUs?: number,
  ): void;
  setTestHostBackend(session: NativeSessionExternal, enabled: boolean): number;
  loadModule(
    path: string,
    reregisterSymbol?: string,
    unregisterSymbol?: string,
  ): NativeModuleExternal;
  unloadModule(mod: NativeModuleExternal): void;
  attachOsModules(
    session: NativeSessionExternal,
    osModulesPath: string,
    clipboardPasteboardName?: string,
    watchSystemEnv?: boolean,
  ): NativeOsModulesExternal;
  detachOsModules(handle: NativeOsModulesExternal): void;
  getStats(): NapiTransportStats;
  resetStats(): void;
  setForceCopyExternalBuffers(enabled: boolean): void;
  buildInfo(): NapiBuildInfo;
}

export interface NapiSessionOptions {
  /** Explicit path to `nv_host_napi.node` (defaults to `NV_HOST_NAPI_ADDON` or co-located build). */
  readonly addonPath?: string;
  /** Optional already-loaded `NvNapiAddon` instance. */
  readonly addon?: NvNapiAddon;
  /** Optional non-owned `NvRuntimeHandle` raw address (for Electron/desktop embedded shells). */
  readonly externalHandle?: bigint;
}

export interface NapiModuleOptions {
  /** Optional C symbol `int32_t (*)(void)` to invoke after `dlopen` (e.g. `nv_mod_media_fit_reregister_runtime`). */
  readonly reregisterSymbol?: string;
  /** Optional C symbol `void (*)(void)` to invoke on `dispose()` (e.g. `nv_mod_media_fit_unregister_runtime`). */
  readonly unregisterSymbol?: string;
}

export interface NapiOsModulesOptions {
  /** Optional isolated macOS `NSPasteboard` name for clipboard (defaults to general pasteboard). */
  readonly clipboardPasteboardName?: string;
  /** Start OS `system-env` theme/locale watchers and seed retained snapshots immediately. */
  readonly watchSystemEnv?: boolean;
}

export interface NapiModuleHandle {
  dispose(): void;
}

export interface NapiOsModulesHandle {
  dispose(): void;
}

export interface DefaultTransportOptions {
  /** Explicit path to `libnv_runtime.{dylib,so,dll}` (defaults to `NV_RUNTIME_LIB`). */
  readonly runtimePath?: string;
  /** Explicit path to `nv_host_napi.node` (defaults to `NV_HOST_NAPI_ADDON` or co-located build). */
  readonly addonPath?: string;
  /** Optional path to `libnv_os_modules.{dylib,so,dll}` (defaults to `NV_OS_MODULES_LIB`). */
  readonly osModulesPath?: string;
  /** Override transport selection (`'auto' | 'napi' | 'wasm'`; defaults to `NV_TS_TRANSPORT` or `'auto'`). */
  readonly preference?: 'auto' | 'napi' | 'wasm';
}

interface NodeModuleBuiltin {
  createRequire?(filename: string | URL): (id: string) => unknown;
}

interface NodeFsBuiltin {
  existsSync?(path: string | URL): boolean;
}

interface NodeUrlBuiltin {
  fileURLToPath?(url: string | URL): string;
}

interface NodeProcessLike {
  readonly platform?: string;
  readonly versions?: Record<string, string | undefined>;
  readonly env?: Record<string, string | undefined>;
  getBuiltinModule?(id: string): unknown;
}

function getNodeProcess(): NodeProcessLike | undefined {
  return (globalThis as { process?: NodeProcessLike }).process;
}

/**
 * Returns `true` when executing in a Node-API-capable JS runtime (Node, Bun, Deno, or Electron)
 * rather than a browser sandbox.
 */
export function isNodeApiRuntime(): boolean {
  const proc = getNodeProcess();
  if (!proc?.versions) return false;
  return (
    typeof proc.versions.node === 'string' ||
    typeof proc.versions.bun === 'string' ||
    typeof proc.versions.deno === 'string'
  );
}

/** Returns `true` when executing inside Electron (where V8's sandbox may forbid external buffers). */
export function isElectronRuntime(): boolean {
  const proc = getNodeProcess();
  return typeof proc?.versions?.electron === 'string';
}

function resolveBuiltin<T>(id: string): T | null {
  const proc = getNodeProcess();
  if (typeof proc?.getBuiltinModule === 'function') {
    return (proc.getBuiltinModule(id) as T | undefined) ?? null;
  }
  const req = (globalThis as { require?: (name: string) => unknown }).require;
  if (typeof req === 'function') {
    try {
      return req(id) as T;
    } catch {
      return null;
    }
  }
  return null;
}

function toFsPath(candidate: string | URL): string {
  if (typeof candidate === 'string') return candidate;
  const urlMod = resolveBuiltin<NodeUrlBuiltin>('node:url');
  if (urlMod?.fileURLToPath) return urlMod.fileURLToPath(candidate.href);
  return candidate.pathname;
}

function dylibName(stem: string): string {
  const plat = getNodeProcess()?.platform;
  if (plat === 'darwin') return `lib${stem}.dylib`;
  if (plat === 'win32') return `${stem}.dll`;
  return `lib${stem}.so`;
}

function parentDirUrl(url: URL): URL | null {
  const parent = new URL('../', url);
  return parent.href === url.href ? null : parent;
}

function collectWorkspaceTargetCandidates(
  baseUrl: string | URL,
  relTargetPaths: readonly string[],
  fsMod: NodeFsBuiltin | null,
): string[] {
  const out: string[] = [];
  let cur: URL | null;
  try {
    cur = new URL('./', baseUrl);
  } catch {
    return out;
  }
  for (let depth = 0; depth < 6 && cur; depth += 1) {
    const cargoPath = toFsPath(new URL('Cargo.toml', cur));
    if (fsMod?.existsSync?.(cargoPath)) {
      for (const rel of relTargetPaths) {
        out.push(toFsPath(new URL(`target/${rel}`, cur)));
      }
    }
    cur = parentDirUrl(cur);
  }
  return out;
}

let _cachedAddonPath: string | null = null;
let _cachedAddon: NvNapiAddon | null = null;

/**
 * Loads `nv_host_napi.node` in Node, Bun, Deno, or Electron, returning `null` in browsers or when
 * the native addon binary is not built/installed.
 */
export function loadNapiAddon(addonPath?: string): NvNapiAddon | null {
  if (!isNodeApiRuntime()) return null;
  const fsMod = resolveBuiltin<NodeFsBuiltin>('node:fs');
  const modBuiltin = resolveBuiltin<NodeModuleBuiltin>('node:module');
  const globalReq = (globalThis as { require?: (id: string) => unknown }).require;
  const req =
    modBuiltin?.createRequire?.(import.meta.url) ??
    (typeof globalReq === 'function' ? globalReq : null);
  if (!req) return null;

  const proc = getNodeProcess();
  const candidates: Array<string | URL> = [];
  if (addonPath) candidates.push(addonPath);
  const envPath = proc?.env?.NV_HOST_NAPI_ADDON;
  if (envPath) candidates.push(envPath);
  const addonDir1 = new URL('../', import.meta.url);
  const addonDir2 = parentDirUrl(addonDir1);
  if (addonDir2) candidates.push(new URL('napi/build/nv_host_napi.node', addonDir2));
  candidates.push(new URL('napi/build/nv_host_napi.node', addonDir1));

  for (const cand of candidates) {
    const p = toFsPath(cand);
    if (fsMod?.existsSync && !fsMod.existsSync(p)) continue;
    if (_cachedAddon && _cachedAddonPath === p) return _cachedAddon;
    try {
      const loaded = req(p) as NvNapiAddon;
      if (loaded && typeof loaded.openRuntime === 'function') {
        _cachedAddonPath = p;
        _cachedAddon = loaded;
        return loaded;
      }
    } catch {
      // Try next candidate path.
    }
  }
  return null;
}

/**
 * Resolves `libnv_runtime.{dylib,so,dll}` from an explicit path, `NV_RUNTIME_LIB`, or standard
 * workspace Cargo target directories (`release` preferred over `debug`).
 */
export function resolveRuntimeLibraryPath(explicitPath?: string): string | null {
  if (!isNodeApiRuntime()) return null;
  const fsMod = resolveBuiltin<NodeFsBuiltin>('node:fs');
  const proc = getNodeProcess();
  const libName = dylibName('nv_runtime');
  const candidates: Array<string | URL> = [];
  if (explicitPath) candidates.push(explicitPath);
  const envPath = proc?.env?.NV_RUNTIME_LIB;
  if (envPath) candidates.push(envPath);
  const targetDir = proc?.env?.CARGO_TARGET_DIR;
  if (targetDir) {
    candidates.push(`${targetDir}/release/${libName}`);
    candidates.push(`${targetDir}/debug/${libName}`);
  }
  candidates.push(
    ...collectWorkspaceTargetCandidates(import.meta.url, [`release/${libName}`, `debug/${libName}`], fsMod),
  );

  for (const cand of candidates) {
    const p = toFsPath(cand);
    if (!fsMod?.existsSync || fsMod.existsSync(p)) {
      return p;
    }
  }
  return null;
}

/**
 * `NvRuntimeRouterBridge` backed by a live `NapiRuntimeSession` (`libnv_runtime`).
 * Exposes `invokeSyncFast` so `RuntimeRouterTransport.invokeSync` avoids allocating a wrapper object.
 */
export class NapiRuntimeBridge implements NvRuntimeRouterBridge {
  private readonly addon: NvNapiAddon;
  private readonly session: NativeSessionExternal;

  constructor(addon: NvNapiAddon, session: NativeSessionExternal) {
    this.addon = addon;
    this.session = session;
  }

  invokeSyncFast(
    ownerTag: bigint,
    serviceId: number,
    methodId: number,
    request: Uint8Array,
  ): Uint8Array {
    return this.addon.invokeSync(this.session, ownerTag, serviceId, methodId, request);
  }

  invokeHostService(
    ownerTag: bigint,
    serviceId: number,
    methodId: number,
    request: Uint8Array,
    outCap: number,
    onComplete?: NvRouterCompleteFn,
  ): NvRouterInvokeResult {
    return this.addon.invokeHostService(
      this.session,
      ownerTag,
      serviceId,
      methodId,
      request,
      outCap,
      onComplete,
    );
  }

  cancelHostRequest(ownerTag: bigint, requestId: bigint): number {
    return this.addon.cancelHostRequest(this.session, ownerTag, requestId);
  }

  setHostEventCallback(cb: NvRouterEventFn | null): number {
    return this.addon.setHostEventCallback(this.session, cb);
  }
}

/**
 * Live headless `libnv_runtime` session accessed over the zero-copy Node-API addon.
 *
 * Shared across any number of `RuntimeRouterTransport` instances and loaded per-module native
 * libraries (`impl = "rust"` cdylibs + `libnv_os_modules` desktop host modules).
 */
export class NapiRuntimeSession {
  readonly addon: NvNapiAddon;
  private readonly handle: NativeSessionExternal;
  private disposed = false;

  private constructor(addon: NvNapiAddon, handle: NativeSessionExternal) {
    this.addon = addon;
    this.handle = handle;
  }

  /** Opens `libnv_runtime` and creates a headless runtime session (or attaches an external handle). */
  static open(runtimePath?: string, options?: NapiSessionOptions): NapiRuntimeSession {
    const addon = options?.addon ?? loadNapiAddon(options?.addonPath);
    if (!addon) {
      throw new DirectError(
        ModStatus.Unsupported,
        'Native Node-API addon (nv_host_napi.node) is unavailable; build packages/core/host-ts/napi/build.mjs or set NV_HOST_NAPI_ADDON.',
      );
    }
    const resolvedRt = resolveRuntimeLibraryPath(runtimePath);
    if (!resolvedRt) {
      throw new DirectError(
        ModStatus.Unsupported,
        'libnv_runtime shared library not found; build nativeview-runtime-cdylib or set NV_RUNTIME_LIB.',
      );
    }
    const handle = addon.openRuntime(resolvedRt, options?.externalHandle);
    return new NapiRuntimeSession(addon, handle);
  }

  /** Creates a `RuntimeRouterTransport` bound to this session. */
  createTransport(ownerTag?: bigint): RuntimeRouterTransport {
    return new RuntimeRouterTransport(new NapiRuntimeBridge(this.addon, this.handle), ownerTag);
  }

  /** Dynamically loads a per-module `impl = "rust"` cdylib (`libnativeview_<cap>.{dylib,so,dll}`). */
  loadModule(modulePath: string, options?: NapiModuleOptions): NapiModuleHandle {
    const ext = this.addon.loadModule(
      modulePath,
      options?.reregisterSymbol,
      options?.unregisterSymbol,
    );
    let closed = false;
    return {
      dispose: (): void => {
        if (closed) return;
        closed = true;
        this.addon.unloadModule(ext);
      },
    };
  }

  /**
   * Loads `libnv_os_modules.{dylib,so,dll}` and registers desktop native OS host modules
   * (`clipboard`, `system-env`, `filesystem`, `haptics`, `secure-store`, `linking`, `app-scene`)
   * onto `libnv_runtime` so unchanged TS clients (`ClipboardClient`, `SystemEnvClient`, ...) work
   * natively in Node / Bun / Deno / Electron.
   */
  attachOsModules(osModulesPath: string, options?: NapiOsModulesOptions): NapiOsModulesHandle {
    const ext = this.addon.attachOsModules(
      this.handle,
      osModulesPath,
      options?.clipboardPasteboardName,
      options?.watchSystemEnv ?? false,
    );
    let closed = false;
    return {
      dispose: (): void => {
        if (closed) return;
        closed = true;
        this.addon.detachOsModules(ext);
      },
    };
  }

  pushHostEvent(serviceId: number, eventId: number, payload: Uint8Array): number {
    return this.addon.pushHostEvent(this.handle, serviceId, eventId, payload);
  }

  directEventEmit(serviceId: number, eventId: number, flags: number, payload: Uint8Array): number {
    return this.addon.directEventEmit(this.handle, serviceId, eventId, flags, payload);
  }

  completeHostRequest(requestId: bigint, status: number, payload: Uint8Array): number {
    return this.addon.completeHostRequest(this.handle, requestId, status, payload);
  }

  completeHostRequestOnWorker(
    requestId: bigint,
    status: number,
    payload: Uint8Array,
    delayUs?: number,
  ): void {
    this.addon.completeHostRequestOnWorker(this.handle, requestId, status, payload, delayUs);
  }

  setTestHostBackend(enabled: boolean): number {
    return this.addon.setTestHostBackend(this.handle, enabled);
  }

  stats(): NapiTransportStats {
    return this.addon.getStats();
  }

  resetStats(): void {
    this.addon.resetStats();
  }

  setForceCopyExternalBuffers(enabled: boolean): void {
    this.addon.setForceCopyExternalBuffers(enabled);
  }

  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.addon.disposeSession(this.handle);
  }
}

let _defaultNativeSession: NapiRuntimeSession | null = null;
let _defaultNativeTransport: RuntimeRouterTransport | null = null;
let _defaultOsModules: NapiOsModulesHandle | null = null;

/** Returns the shared process-wide default `NapiRuntimeSession` if attached, else `null`. */
export function getDefaultNativeSession(): NapiRuntimeSession | null {
  return _defaultNativeSession;
}

const _defaultLoadedModules = new Map<string, NapiModuleHandle>();

/** Disposes the cached default native session/transport (primarily for tests). */
export function disposeDefaultNativeRuntime(): void {
  for (const mod of _defaultLoadedModules.values()) {
    mod.dispose();
  }
  _defaultLoadedModules.clear();
  if (_defaultOsModules) {
    _defaultOsModules.dispose();
    _defaultOsModules = null;
  }
  if (_defaultNativeTransport) {
    NvServiceRegistry.clearDefaultTransportIf(_defaultNativeTransport);
    _defaultNativeTransport.dispose();
    _defaultNativeTransport = null;
  }
  if (_defaultNativeSession) {
    _defaultNativeSession.dispose();
    _defaultNativeSession = null;
  }
}

/**
 * Reusable default-loader helper for `impl = "rust"` module packages (`media-fit`, `storage`,
 * `http`, ...): in Node/Bun/Deno/Electron (unless `NV_TS_TRANSPORT=wasm`), ensures the default
 * `NapiRuntimeSession` is attached and loads `lib<moduleStem>.{dylib,so,dll}` from `envVar` or
 * standard build directories. Returns `true` if loaded natively, `false` to fall back to WASM.
 */
export function tryAutoLoadNativeModule(
  moduleStem: string,
  options?: NapiModuleOptions & { readonly envVar?: string; readonly moduleUrl?: string },
): boolean {
  if (!isNodeApiRuntime()) return false;
  const proc = getNodeProcess();
  if (proc?.env?.NV_TS_TRANSPORT === 'wasm') return false;
  if (_defaultLoadedModules.has(moduleStem)) {
    if (_defaultNativeTransport && !NvServiceRegistry.defaultTransport()) {
      NvServiceRegistry.setDefaultTransport(_defaultNativeTransport);
    }
    return true;
  }
  const fsMod = resolveBuiltin<NodeFsBuiltin>('node:fs');
  const libName = dylibName(moduleStem);
  const candidates: Array<string | URL> = [];
  if (options?.envVar) {
    const envVal = proc?.env?.[options.envVar];
    if (envVal) candidates.push(envVal);
  }
  const targetDir = proc?.env?.CARGO_TARGET_DIR;
  if (targetDir) {
    candidates.push(`${targetDir}/release/${libName}`);
    candidates.push(`${targetDir}/debug/${libName}`);
  }
  const baseUrl = options?.moduleUrl ?? import.meta.url;
  candidates.push(
    ...collectWorkspaceTargetCandidates(baseUrl, [`release/${libName}`, `debug/${libName}`], fsMod),
  );

  let foundPath: string | null = null;
  for (const cand of candidates) {
    const p = toFsPath(cand);
    if (!fsMod?.existsSync || fsMod.existsSync(p)) {
      foundPath = p;
      break;
    }
  }
  if (!foundPath) return false;
  if (!tryAttachDefaultNativeRuntime()) return false;
  if (!_defaultNativeSession) return false;
  try {
    const handle = _defaultNativeSession.loadModule(foundPath, options);
    _defaultLoadedModules.set(moduleStem, handle);
    return true;
  } catch {
    return false;
  }
}

/**
 * Attempts to open the shared Node-API runtime session (`libnv_runtime`) and install its
 * `RuntimeRouterTransport` as `NvServiceRegistry.defaultTransport()`. Returns `null` in browsers
 * or when either `nv_host_napi.node` or `libnv_runtime` is unavailable.
 */
export function tryAttachDefaultNativeRuntime(
  options?: DefaultTransportOptions,
): RuntimeRouterTransport | null {
  if (!isNodeApiRuntime()) return null;
  if (_defaultNativeTransport) {
    if (!NvServiceRegistry.defaultTransport()) {
      NvServiceRegistry.setDefaultTransport(_defaultNativeTransport);
    }
    return _defaultNativeTransport;
  }
  const addon = loadNapiAddon(options?.addonPath);
  if (!addon) return null;
  const rtPath = resolveRuntimeLibraryPath(options?.runtimePath);
  if (!rtPath) return null;
  try {
    const session = NapiRuntimeSession.open(rtPath, { addon });
    const proc = getNodeProcess();
    const osPath = options?.osModulesPath ?? proc?.env?.NV_OS_MODULES_LIB;
    if (osPath) {
      try {
        _defaultOsModules = session.attachOsModules(osPath);
      } catch {
        // Optional OS modules library unavailable or incompatible; continue with core runtime.
      }
    }
    const tx = session.createTransport();
    _defaultNativeSession = session;
    _defaultNativeTransport = tx;
    if (!NvServiceRegistry.defaultTransport()) {
      NvServiceRegistry.setDefaultTransport(tx);
    }
    return tx;
  } catch {
    return null;
  }
}

/**
 * Resolves the default `NvServiceTransport` for the active JavaScript runtime:
 * - Browsers: always returns `WasmServiceRouter` (zero native probing).
 * - Node / Bun / Deno / Electron: prefers the native Node-API `RuntimeRouterTransport` when
 *   available (unless `preference === 'wasm'` or `NV_TS_TRANSPORT=wasm`), otherwise falls back
 *   cleanly to `WasmServiceRouter`.
 */
export function resolveDefaultTransport(options?: DefaultTransportOptions): NvServiceTransport {
  const existing = NvServiceRegistry.defaultTransport();
  if (existing) return existing;

  const envPref = getNodeProcess()?.env?.NV_TS_TRANSPORT;
  const pref = options?.preference ?? (envPref === 'napi' || envPref === 'wasm' ? envPref : 'auto');

  if (pref !== 'wasm' && isNodeApiRuntime()) {
    const nativeTx = tryAttachDefaultNativeRuntime(options);
    if (nativeTx) return nativeTx;
    if (pref === 'napi') {
      throw new DirectError(
        ModStatus.Unsupported,
        'NV_TS_TRANSPORT=napi requested, but nv_host_napi.node or libnv_runtime could not be loaded.',
      );
    }
  }
  return getDefaultWasmRouter();
}

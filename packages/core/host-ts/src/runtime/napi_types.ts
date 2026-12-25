/**
 * Public TypeScript types and option interfaces for the Node-API (`NAPI_VERSION 8`) transport.
 */
import type {
  NvRouterCompleteFn,
  NvRouterEventFn,
  NvRouterInvokeResult,
} from './router_transport.ts';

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

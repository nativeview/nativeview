/**
 * Module-wide service registry (lazy default module loaders, provider/event factories, and
 * explicit overrides) plus in-process `NvLocalEventHub` for standalone module events.
 */
import { NV_DIRECT_EVENT_FLAG_RETAINED } from '../generated/nv_abi.generated.ts';
import { DirectError, ModStatus } from './direct_hybrid.ts';
import type { DirectCallOptions } from './direct_wasm.ts';
import {
  NvEventChannel,
  type NvRawHostEvent,
  type NvServiceTransport,
} from './service_transport.ts';

/**
 * In-process `NvServiceTransport` delivering push events (with retained snapshot replay) to
 * zero-arg clients when a module is used standalone without an attached Native View runtime.
 */
export class NvLocalEventHub implements NvServiceTransport {
  private readonly channels = new Map<number, Set<NvEventChannel<NvRawHostEvent>>>();
  private readonly retained = new Map<number, Map<number, NvRawHostEvent>>();

  invokeSync(_serviceId: number, _methodId: number, _request: Uint8Array): Uint8Array {
    throw new DirectError(ModStatus.Unsupported, 'NvLocalEventHub only delivers events');
  }

  invokeAsync(
    _serviceId: number,
    _methodId: number,
    _request: Uint8Array,
    _options?: DirectCallOptions,
  ): Promise<Uint8Array> {
    return Promise.reject(new DirectError(ModStatus.Unsupported, 'NvLocalEventHub only delivers events'));
  }

  /** Emits one raw event to all active subscribers for `serviceId`, caching it if retained. */
  emit(serviceId: number, eventId: number, flags: number, payload: Uint8Array): void {
    const ev: NvRawHostEvent = { serviceId, eventId, flags, payload };
    if ((flags & NV_DIRECT_EVENT_FLAG_RETAINED) !== 0) {
      let byEvent = this.retained.get(serviceId);
      if (!byEvent) {
        byEvent = new Map();
        this.retained.set(serviceId, byEvent);
      }
      byEvent.set(eventId, ev);
    }
    const targets = this.channels.get(serviceId);
    if (!targets || targets.size === 0) return;
    for (const ch of Array.from(targets)) {
      ch.push(ev);
    }
  }

  events(serviceId: number, signal?: AbortSignal): AsyncIterable<NvRawHostEvent> {
    const ch = new NvEventChannel<NvRawHostEvent>(() => {
      const set = this.channels.get(serviceId);
      if (set) {
        set.delete(ch);
        if (set.size === 0) this.channels.delete(serviceId);
      }
    }, signal);
    if (!signal?.aborted) {
      let set = this.channels.get(serviceId);
      if (!set) {
        set = new Set();
        this.channels.set(serviceId, set);
      }
      set.add(ch);
      const byEvent = this.retained.get(serviceId);
      if (byEvent) {
        for (const ev of byEvent.values()) {
          ch.push(ev);
        }
      }
    }
    return ch;
  }
}

const _providers = new Map<number, unknown>();
const _defaultProviderFactories = new Map<number, () => unknown>();
const _defaultProviders = new Map<number, unknown>();
const _defaultModuleLoaders = new Map<number, () => void>();
const _loadedModules = new Set<number>();
let _defaultTransport: NvServiceTransport | null = null;
const _eventTransports = new Map<number, NvServiceTransport>();
const _defaultEventFactories = new Map<number, () => NvServiceTransport>();
const _defaultEventTransports = new Map<number, NvServiceTransport>();
let _defaultsCleared = false;

/**
 * Module-wide registry of in-process providers, lazy default loaders/factories, per-service
 * local event hubs, and the default `NvServiceTransport` used by `new <Name>Client()`.
 */
export const NvServiceRegistry = {
  /** Registers a lazy one-time module loader invoked on first `new <Name>Client()` construction. */
  registerDefaultModuleLoader(serviceId: number, loader: () => void): void {
    if (!_defaultModuleLoaders.has(serviceId)) {
      _defaultModuleLoaders.set(serviceId, loader);
    }
  },
  /** Invokes any registered default module loader for `serviceId` at most once. */
  ensureModuleLoaded(serviceId: number): void {
    if (_defaultsCleared || _loadedModules.has(serviceId)) return;
    const loader = _defaultModuleLoaders.get(serviceId);
    if (!loader) return;
    _loadedModules.add(serviceId);
    loader();
  },
  /** Registers an explicit in-process provider override for `serviceId` (zero FFI hop). */
  registerProvider(serviceId: number, provider: unknown): void {
    _providers.set(serviceId, provider);
  },
  /** Removes any explicit in-process provider override for `serviceId` (leaving defaults intact). */
  unregisterProvider(serviceId: number): void {
    _providers.delete(serviceId);
  },
  /** Registers a lazy default provider factory (invoked at most once on first lookup). */
  registerDefaultProviderFactory(serviceId: number, factory: () => unknown): void {
    if (!_defaultProviderFactories.has(serviceId)) {
      _defaultProviderFactories.set(serviceId, factory);
    }
  },
  provider<T>(serviceId: number): T | null {
    if (_providers.has(serviceId)) return _providers.get(serviceId) as T;
    if (_defaultsCleared) return null;
    if (_defaultProviders.has(serviceId)) return _defaultProviders.get(serviceId) as T;
    const factory = _defaultProviderFactories.get(serviceId);
    if (!factory) return null;
    const created = factory();
    if (!_defaultsCleared) _defaultProviders.set(serviceId, created);
    return created as T;
  },
  setDefaultTransport(transport: NvServiceTransport | null): void {
    _defaultTransport = transport;
  },
  /** Clears the default transport only if it is identical (`===`) to `expected`. */
  clearDefaultTransportIf(expected: NvServiceTransport): void {
    if (_defaultTransport === expected) _defaultTransport = null;
  },
  defaultTransport(): NvServiceTransport | null {
    return _defaultTransport;
  },
  registerEventTransport(serviceId: number, transport: NvServiceTransport): void {
    _eventTransports.set(serviceId, transport);
  },
  unregisterEventTransport(serviceId: number): void {
    _eventTransports.delete(serviceId);
  },
  registerDefaultEventTransportFactory(serviceId: number, factory: () => NvServiceTransport): void {
    if (!_defaultEventFactories.has(serviceId)) {
      _defaultEventFactories.set(serviceId, factory);
    }
  },
  eventTransport(serviceId: number): NvServiceTransport | null {
    if (_defaultTransport) return _defaultTransport;
    const explicit = _eventTransports.get(serviceId);
    if (explicit) return explicit;
    if (_defaultsCleared) return null;
    const existing = _defaultEventTransports.get(serviceId);
    if (existing) return existing;
    const factory = _defaultEventFactories.get(serviceId);
    if (!factory) return null;
    const created = factory();
    if (!_defaultsCleared) _defaultEventTransports.set(serviceId, created);
    return created;
  },
  /** Clears active providers, transports, and suppresses default factories until `restoreDefaults()`. */
  clear(): void {
    _providers.clear();
    _defaultProviders.clear();
    _loadedModules.clear();
    _defaultTransport = null;
    _eventTransports.clear();
    _defaultEventTransports.clear();
    _defaultsCleared = true;
  },
  /** Re-enables module-registered default loaders and factories after `clear()`. */
  restoreDefaults(): void {
    _defaultsCleared = false;
  },
} as const;

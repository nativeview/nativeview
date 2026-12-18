/**
 * Byte-level service transport and `AsyncIterable` event channel shared by generated TypeScript
 * caller clients across browsers, Node, WASM hosts, and runtime routers.
 */
import type { Key64 } from '../codec/key64.ts';
import type { DirectCallOptions } from './direct_wasm.ts';

export interface NvRawHostEvent {
  readonly serviceId: number;
  readonly eventId: number;
  readonly flags: number;
  readonly payload: Uint8Array;
}

export interface NvServiceTransport {
  verifySchema?(serviceId: number, schemaHash: Key64, serviceName: string): void;
  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array;
  invokeAsync(
    serviceId: number,
    methodId: number,
    request: Uint8Array,
    options?: DirectCallOptions,
  ): Promise<Uint8Array>;
  events(serviceId: number, signal?: AbortSignal): AsyncIterable<NvRawHostEvent>;
}

export interface NvEventChannelOptions {
  /**
   * Maximum buffered items when producers outpace consumers (`0` or omitted = unbounded).
   * When exceeded, the oldest buffered item is dropped and `droppedCount` is incremented.
   */
  readonly maxBuffer?: number;
}

/**
 * Push-to-pull `AsyncIterable<T>` queue supporting `AbortSignal`, optional bounded drop-oldest
 * buffering, and `for await` early-break cleanup. Used by transports and in-process hosts to
 * expose typed module events.
 */
export class NvEventChannel<T> implements AsyncIterable<T> {
  private queue: Array<T | undefined> = [];
  private queueHead = 0;
  private waiters: Array<((res: IteratorResult<T>) => void) | undefined> = [];
  private waiterHead = 0;
  private closed = false;
  private dropped = 0;
  private readonly maxBuffer: number;
  private readonly onDispose: (() => void) | undefined;
  private readonly signal: AbortSignal | undefined;
  private readonly onAbort: (() => void) | undefined;

  constructor(onDispose?: () => void, signal?: AbortSignal, options?: NvEventChannelOptions) {
    this.onDispose = onDispose;
    this.signal = signal;
    this.maxBuffer = Math.max(0, Math.floor(options?.maxBuffer ?? 0));
    if (signal) {
      if (signal.aborted) {
        this.close();
      } else {
        this.onAbort = () => this.close();
        signal.addEventListener('abort', this.onAbort, { once: true });
      }
    }
  }

  get droppedCount(): number {
    return this.dropped;
  }

  get bufferedCount(): number {
    return this.queue.length - this.queueHead;
  }

  private dequeueItem(): T {
    const item = this.queue[this.queueHead] as T;
    this.queue[this.queueHead] = undefined;
    this.queueHead += 1;
    if (this.queueHead === this.queue.length) {
      this.queue.length = 0;
      this.queueHead = 0;
    } else if (this.queueHead >= 32 && this.queueHead * 2 >= this.queue.length) {
      this.queue = this.queue.slice(this.queueHead);
      this.queueHead = 0;
    }
    return item;
  }

  private dequeueWaiter(): ((res: IteratorResult<T>) => void) | undefined {
    if (this.waiterHead >= this.waiters.length) return undefined;
    const w = this.waiters[this.waiterHead];
    this.waiters[this.waiterHead] = undefined;
    this.waiterHead += 1;
    if (this.waiterHead === this.waiters.length) {
      this.waiters.length = 0;
      this.waiterHead = 0;
    } else if (this.waiterHead >= 32 && this.waiterHead * 2 >= this.waiters.length) {
      this.waiters = this.waiters.slice(this.waiterHead);
      this.waiterHead = 0;
    }
    return w;
  }

  push(item: T): void {
    if (this.closed) return;
    const waiter = this.dequeueWaiter();
    if (waiter) {
      waiter({ value: item, done: false });
    } else {
      if (this.maxBuffer > 0 && this.bufferedCount >= this.maxBuffer) {
        this.dequeueItem();
        this.dropped += 1;
      }
      this.queue.push(item);
    }
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    if (this.signal && this.onAbort) {
      this.signal.removeEventListener('abort', this.onAbort);
    }
    let w = this.dequeueWaiter();
    while (w) {
      w({ value: undefined as unknown as T, done: true });
      w = this.dequeueWaiter();
    }
    this.onDispose?.();
  }

  [Symbol.asyncIterator](): AsyncIterator<T> {
    return {
      next: (): Promise<IteratorResult<T>> => {
        if (this.bufferedCount > 0) {
          return Promise.resolve({ value: this.dequeueItem(), done: false });
        }
        if (this.closed) {
          return Promise.resolve({ value: undefined as unknown as T, done: true });
        }
        return new Promise((resolve) => {
          this.waiters.push(resolve);
        });
      },
      return: (): Promise<IteratorResult<T>> => {
        this.close();
        return Promise.resolve({ value: undefined as unknown as T, done: true });
      },
    };
  }
}

const _registeredProviders = new Map<number, unknown>();
let _defaultTransport: NvServiceTransport | null = null;

/**
 * Module-wide registry of in-process providers and the default `NvServiceTransport` used by
 * zero-argument generated client constructors (`new <Name>Client()`).
 */
export const NvServiceRegistry = {
  registerProvider(serviceId: number, provider: unknown): void {
    _registeredProviders.set(serviceId, provider);
  },
  unregisterProvider(serviceId: number): void {
    _registeredProviders.delete(serviceId);
  },
  provider<T>(serviceId: number): T | null {
    const raw = _registeredProviders.get(serviceId);
    return raw !== undefined ? (raw as T) : null;
  },
  setDefaultTransport(transport: NvServiceTransport | null): void {
    _defaultTransport = transport;
  },
  defaultTransport(): NvServiceTransport | null {
    return _defaultTransport;
  },
  clear(): void {
    _registeredProviders.clear();
    _defaultTransport = null;
  },
} as const;

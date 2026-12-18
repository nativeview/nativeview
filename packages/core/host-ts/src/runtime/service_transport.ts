/**
 * Byte-level service transport and `AsyncIterable` event channel shared by generated TypeScript
 * caller clients across browsers, Node, WASM hosts, and runtime routers.
 */
import type { DirectCallOptions } from './direct_wasm.ts';

export interface NvRawHostEvent {
  readonly serviceId: number;
  readonly eventId: number;
  readonly flags: number;
  readonly payload: Uint8Array;
}

export interface NvServiceTransport {
  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array;
  invokeAsync(
    serviceId: number,
    methodId: number,
    request: Uint8Array,
    options?: DirectCallOptions,
  ): Promise<Uint8Array>;
  events(serviceId: number, signal?: AbortSignal): AsyncIterable<NvRawHostEvent>;
}

/**
 * Push-to-pull `AsyncIterable<T>` queue supporting `AbortSignal` and `for await` early break
 * cleanup. Used by transports and in-process hosts to expose typed module events.
 */
export class NvEventChannel<T> implements AsyncIterable<T> {
  private readonly queue: T[] = [];
  private readonly waiters: Array<(res: IteratorResult<T>) => void> = [];
  private closed = false;
  private readonly onDispose: (() => void) | undefined;

  constructor(onDispose?: () => void, signal?: AbortSignal) {
    this.onDispose = onDispose;
    if (signal) {
      if (signal.aborted) {
        this.close();
      } else {
        signal.addEventListener('abort', () => this.close(), { once: true });
      }
    }
  }

  push(item: T): void {
    if (this.closed) return;
    const waiter = this.waiters.shift();
    if (waiter) {
      waiter({ value: item, done: false });
    } else {
      this.queue.push(item);
    }
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    while (this.waiters.length > 0) {
      const w = this.waiters.shift()!;
      w({ value: undefined as unknown as T, done: true });
    }
    this.onDispose?.();
  }

  [Symbol.asyncIterator](): AsyncIterator<T> {
    return {
      next: (): Promise<IteratorResult<T>> => {
        if (this.queue.length > 0) {
          return Promise.resolve({ value: this.queue.shift()!, done: false });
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

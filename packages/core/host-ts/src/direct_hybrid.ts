/**
 * Direct-First Hybrid FFI TypeScript/WASM runtime prelude (`ModStatus`, `DirectError`,
 * `DirectByteTransport`, and `DirectEventBus` with retained snapshot replay).
 */
import { Key64 } from './key64.ts';

export const ModStatus = {
  Ok: 0,
  OkNone: 1,
  ErrMessage: -1,
  Unsupported: -2,
  PermissionDenied: -3,
  InvalidArg: -4,
  NotFound: -5,
  Cancelled: -6,
  IoError: -7,
  InternalError: -8,
  SchemaMismatch: -9,
  NullHandle: -10,
  Codec: -11,
} as const;
export type ModStatus = (typeof ModStatus)[keyof typeof ModStatus];

export class DirectError extends Error {
  readonly code: number;

  constructor(code: number, detail: string) {
    super(detail);
    this.name = 'DirectError';
    this.code = code;
  }

  static checkSchema(expected: Key64, actual: Key64): void {
    if (!expected.equals(actual)) {
      throw new DirectError(ModStatus.SchemaMismatch, `expected ${expected}, got ${actual}`);
    }
  }
}

export interface DirectByteTransport {
  callSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array;
  callAsync?(serviceId: number, methodId: number, request: Uint8Array): Promise<Uint8Array>;
}

export type DirectEventListener = (
  serviceId: number,
  eventId: number,
  retained: boolean,
  payload: Uint8Array,
) => void;

/** In-memory Direct-First event bus with retained snapshot replay for web/WASM hosts. */
export class DirectEventBus {
  private readonly listeners = new Set<DirectEventListener>();
  private readonly retained = new Map<string, { serviceId: number; eventId: number; payload: Uint8Array }>();

  publish(serviceId: number, eventId: number, retained: boolean, payload: Uint8Array): void {
    const copy = payload.slice();
    if (retained) {
      this.retained.set(`${serviceId}:${eventId}`, { serviceId, eventId, payload: copy });
    }
    for (const listener of this.listeners) {
      listener(serviceId, eventId, retained, copy);
    }
  }

  subscribe(listener: DirectEventListener, replayRetained = true): () => void {
    this.listeners.add(listener);
    if (replayRetained) {
      for (const snap of this.retained.values()) {
        listener(snap.serviceId, snap.eventId, true, snap.payload.slice());
      }
    }
    return () => {
      this.listeners.delete(listener);
    };
  }
}

/**
 * Shared RAII / `Symbol.dispose` handle base class for serializable `HybridType::Handle` (`u64` on
 * the wire, EXT-4).
 *
 * Zero per-call allocation: `requireRawValue()` is a single check returning `bigint`. Rejects
 * use-after-close and double-close with `DirectError(ModStatus.NullHandle, ...)`.
 */
import { DirectError, ModStatus } from './direct_hybrid.ts';

export type HandleCloser = (rawValue: bigint) => void;

declare const NV_SYMBOL_DISPOSE: unique symbol;
const SYMBOL_DISPOSE: typeof NV_SYMBOL_DISPOSE = ((Symbol as { dispose?: symbol }).dispose ??
  Symbol.for('Symbol.dispose')) as unknown as typeof NV_SYMBOL_DISPOSE;

export class NvHandle {
  private readonly _typeName: string;
  private _raw: bigint;
  private _closer: HandleCloser | null;

  constructor(typeName: string, rawValue: bigint, closer: HandleCloser | null = null) {
    this._typeName = typeName;
    this._raw = rawValue;
    this._closer = rawValue === 0n ? null : closer;
  }

  get isClosed(): boolean {
    return this._raw === 0n;
  }

  /** Returns the non-zero handle ID without allocating, or throws `NullHandle` if closed. */
  requireRawValue(): bigint {
    if (this._raw === 0n) {
      throw new DirectError(ModStatus.NullHandle, `${this._typeName} already closed`);
    }
    return this._raw;
  }

  /** Marks this handle closed and returns its raw ID (used by explicit destroy calls). */
  takeRawValue(): bigint {
    if (this._raw === 0n) {
      throw new DirectError(ModStatus.NullHandle, `${this._typeName} already closed`);
    }
    const id = this._raw;
    this._raw = 0n;
    this._closer = null;
    return id;
  }

  /** Attaches the closer invoked by `close()` and `[Symbol.dispose]()`. */
  bindCloser(closer: HandleCloser): void {
    if (this._raw !== 0n) {
      this._closer = closer;
    }
  }

  /** Explicitly closes this handle. Calling `close()` twice throws `DirectError(ModStatus.NullHandle)`. */
  close(): void {
    if (this._raw === 0n) {
      throw new DirectError(ModStatus.NullHandle, `${this._typeName} already closed`);
    }
    const id = this._raw;
    const closer = this._closer;
    this._raw = 0n;
    this._closer = null;
    if (closer !== null) {
      closer(id);
    }
  }

  /** Explicit Resource Management (`using h = ...`): closes if still open, no-op if already closed. */
  [SYMBOL_DISPOSE](): void {
    if (this._raw !== 0n) {
      this.close();
    }
  }
}

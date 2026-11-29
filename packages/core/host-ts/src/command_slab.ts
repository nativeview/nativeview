/** The frame's imperative per-node table commands (`NveSceneView::commands` + payload bytes), validated once. */
import { NVE_TABLE_COMMAND_LAYOUT, NVE_TABLE_COMMAND_SIZE } from './generated/nve_abi.generated.ts';
import { Key64 } from './key64.ts';
import { SceneError } from './scene_reader.ts';
import { isIntIn } from './table_reader.ts';

const CMD = NVE_TABLE_COMMAND_LAYOUT;

export interface TableCommand {
  readonly tableKey: Key64;
  readonly node: number;
  readonly op: number;
  readonly payloadOff: number;
  readonly payloadLen: number;
}

export class CommandSlab {
  readonly count: number;
  /** Every command's payload bytes. */
  readonly bytes: Uint8Array;
  private readonly view: DataView;

  /** Throws `SceneError` on a partial record or a payload range outside `bytes`. */
  constructor(view: DataView, bytes: Uint8Array) {
    this.view = view;
    this.bytes = bytes;
    if (view.byteLength % NVE_TABLE_COMMAND_SIZE !== 0) {
      throw new SceneError('missingSlab', `commands ${view.byteLength} B is not a multiple of ${NVE_TABLE_COMMAND_SIZE}`);
    }
    this.count = view.byteLength / NVE_TABLE_COMMAND_SIZE;
    for (let i = 0; i < this.count; i++) {
      const off = view.getUint32(i * CMD.size + CMD.payloadOff, true);
      const len = view.getUint32(i * CMD.size + CMD.payloadLen, true);
      if (off > bytes.length || len > bytes.length - off) {
        throw new SceneError('invalidCommand', `command ${i} payload [${off}, +${len}) outside ${bytes.length}`);
      }
    }
  }

  /** Decoded command `i`. */
  at(i: number): TableCommand {
    const at = this.offset(i);
    return {
      tableKey: new Key64(this.view.getUint32(at + CMD.tableKeyLo, true), this.view.getUint32(at + CMD.tableKeyHi, true)),
      node: this.view.getUint32(at + CMD.node, true),
      op: this.view.getUint32(at + CMD.op, true),
      payloadOff: this.view.getUint32(at + CMD.payloadOff, true),
      payloadLen: this.view.getUint32(at + CMD.payloadLen, true),
    };
  }

  /** Borrowed payload bytes of command `i`. */
  payload(i: number): Uint8Array {
    const at = this.offset(i);
    const off = this.view.getUint32(at + CMD.payloadOff, true);
    return this.bytes.subarray(off, off + this.view.getUint32(at + CMD.payloadLen, true));
  }

  private offset(i: number): number {
    if (!isIntIn(i, 0, this.count - 1)) throw new RangeError(`command ${i} outside ${this.count}`);
    return i * CMD.size;
  }
}

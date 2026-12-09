
import { BatchKvBatch, type BatchRecord } from './batch_services_hybrid.generated.ts';

function hex(b: Uint8Array): string {
  return Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
}

const rec: BatchRecord = { label: 'rec', tags: [10, 20, 30], note: 'hi 🌍', magic: [1, 2, 3, 4] };
const kb = new BatchKvBatch();
kb.put('a', Uint8Array.of(0xde, 0xad));
kb.get('a');
kb.incCounter(5n);
kb.sumVec([1, 2, 3], [10, 20, 30, 40]);
kb.echoRecord(rec);

console.log(`KV_REQ=${hex(kb.batchBytes())}`);

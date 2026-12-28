import { DragItemKind, DragOutClient } from '../../web/ts/drag_out_hybrid.generated.js';

// #region start
const client = new DragOutClient();
const result = await client.startDrag({
  items: [{ kind: DragItemKind.File, mimeType: 'application/pdf', text: '/tmp/report.pdf', filename: 'report.pdf' }],
  allowedOperations: 7,
  originX: 24,
  originY: 24,
});
void result.accepted;
// #endregion start

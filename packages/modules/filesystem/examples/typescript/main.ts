import { NvServiceRegistry } from '@nativeview/host';
import {
  FilesystemClient,
  StandardPathKind,
  type FilesystemProvider,
} from '../../js/index.ts';

function runQuickstart(): string {
  // #region quickstart
  const fs = new FilesystemClient();
  const docs = fs.standardPath(StandardPathKind.Documents);
  // #endregion quickstart
  return docs;
}

const provider: FilesystemProvider = {
  standardPath: () => '/mem/documents',
  pickFiles: async () => ['/mem/documents/notes.txt'],
  saveFile: async (opts) => `/mem/documents/${opts.defaultName ?? 'export.txt'}`,
};

NvServiceRegistry.registerProvider(FilesystemClient.SERVICE_ID, provider);
try {
  const docs = runQuickstart();
  if (docs !== '/mem/documents') {
    throw new Error(`unexpected path: ${docs}`);
  }
  console.log(`TypeScript FilesystemClient example passed: ${docs}`);
} finally {
  NvServiceRegistry.clear();
}

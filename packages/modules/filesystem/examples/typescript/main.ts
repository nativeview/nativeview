import { NvServiceRegistry } from '@nativeview/host';
import {
  FilesystemClient,
  GrantState,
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
  capabilities: () => ({
    supportsAppStorage: true,
    supportsUserDirs: true,
    supportsPickFiles: true,
    supportsPickDirectories: true,
    supportsSaveInPlace: true,
    supportsFileIo: true,
    supportsPersistableGrants: true,
    supportsRawPaths: true,
  }),
  standardPath: () => '/mem/documents',
  pickFiles: async () => ['/mem/documents/notes.txt'],
  saveFile: async (opts) => `/mem/documents/${opts.defaultName ?? 'export.txt'}`,
  readFile: async () => new Uint8Array(),
  writeFile: async () => {},
  deleteFile: async () => {},
  persistGrant: async (uri) => uri,
  resolveGrant: async (token) => token,
  checkGrant: async () => GrantState.Granted,
  requestGrant: async () => GrantState.Granted,
  releaseGrant: async () => {},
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

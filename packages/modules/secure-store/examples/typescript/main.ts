import { NvServiceRegistry } from '@nativeview/host';
import { SecureStoreClient, type SecureStoreProvider } from '../../js/index.ts';

function runQuickstart(): Uint8Array | null {
  // #region quickstart
  const store = new SecureStoreClient();
  store.set('com.example.myapp', 'api-token', new TextEncoder().encode('sk_demo'));
  const secret = store.get('com.example.myapp', 'api-token');
  store.delete('com.example.myapp', 'api-token');
  // #endregion quickstart
  return secret;
}

const entries = new Map<string, Uint8Array>();
const provider: SecureStoreProvider = {
  get: (svc, acct) => entries.get(`${svc}\0${acct}`) ?? null,
  set: (svc, acct, sec) => {
    entries.set(`${svc}\0${acct}`, new Uint8Array(sec));
  },
  delete: (svc, acct) => entries.delete(`${svc}\0${acct}`),
};

NvServiceRegistry.registerProvider(SecureStoreClient.SERVICE_ID, provider);
try {
  const secret = runQuickstart();
  if (!secret || new TextDecoder().decode(secret) !== 'sk_demo') {
    throw new Error('unexpected secret');
  }
  console.log('TypeScript SecureStoreClient example passed');
} finally {
  NvServiceRegistry.clear();
}

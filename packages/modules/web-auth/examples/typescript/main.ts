import { NvServiceRegistry } from '@nativeview/host';
import {
  WebAuthClient,
  WebAuthOutcome,
  type WebAuthProvider,
  type WebAuthRequest,
  type WebAuthResult,
} from '../../js/index.ts';

const provider: WebAuthProvider = {
  canAuthenticate: () => true,
  authenticate: async (req: WebAuthRequest): Promise<WebAuthResult> => ({
    outcome: WebAuthOutcome.Completed,
    callbackUrl: `${req.callbackScheme}://callback?code=demo-code&state=s1`,
  }),
  cancelSession: () => {},
};

NvServiceRegistry.registerProvider(WebAuthClient.SERVICE_ID, provider);

try {
  // #region quickstart
  const auth = new WebAuthClient();
  const available = auth.canAuthenticate();
  const result = await auth.authenticate({
    url: 'https://idp.example.com/authorize?state=s1',
    callbackScheme: 'myapp',
    ephemeralSession: true,
  });
  // #endregion quickstart

  if (!available || result.outcome !== WebAuthOutcome.Completed) {
    throw new Error('expected completed web-auth result');
  }
  if (result.callbackUrl !== 'myapp://callback?code=demo-code&state=s1') {
    throw new Error(`unexpected callbackUrl: ${result.callbackUrl}`);
  }
  console.log(`TypeScript WebAuthClient example passed: ${result.callbackUrl}`);
} finally {
  NvServiceRegistry.clear();
}

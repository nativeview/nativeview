import { BiometricsClient, Verification } from '../../web/ts/biometrics_hybrid.generated.js';

export async function signIn(optionsJson: string): Promise<string> {
  // #region check
  const response = await new BiometricsClient().authenticatePasskey({
    optionsJson, rpId: 'example.com', userVerification: Verification.Required, conditional: false,
  });
  // #endregion check
  return response;
}

import { FontsClient } from '../../web/ts/fonts_hybrid.generated.js';

export async function registerBrandFont(url: string) {
  // #region register
  const font = await new FontsClient().registerFile('Brand Sans', url);
  // #endregion register
  return font;
}

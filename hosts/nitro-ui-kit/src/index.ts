export const NV_NITRO_UI_KIT_VERSION = '0.2.0';
export const NV_NITRO_UI_SDK_VERSION = '0.6.1';

/** Structural contract matching `nitro-links` 0.6.1 (`Linking.openURL`). */
export interface NitroLinksModule {
  openURL(url: string): Promise<void>;
}

/** Opens an outbound URL via `nitro-links`, returning `false` on invalid schemes or rejected opens. */
export async function openNitroLink(links: NitroLinksModule, url: string): Promise<boolean> {
  const trimmed = url.trim();
  if (!/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(trimmed)) return false;
  try {
    await links.openURL(trimmed);
    return true;
  } catch {
    return false;
  }
}

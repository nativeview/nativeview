export function createSystemEnvHost(events, status) {
  let theme = { colorScheme: 2, contrast: 1, reducedMotion: true, reducedTransparency: false, accentRgba: 0x11223344, fontScaleX1000: 1250, scaleFactorX100: 200 };
  globalThis.__nvEnv = {
    emit: (t) => events.themeChanged(t),
    setTheme: (t) => { theme = t; },
    status,
  };
  return {
    getTheme: () => theme,
    getLocale: () => {
      if (globalThis.__nvLocaleFail) throw Object.assign(new Error('nope'), { code: status.NotFound });
      return { tag: 'de-CH', language: 'de', region: 'CH', textDirection: 0, uses24hClock: true, timezone: 'Europe/Zurich' };
    },
  };
}

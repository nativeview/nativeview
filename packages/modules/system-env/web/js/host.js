// @ts-check
/**
 * Browser implementation of the `SystemEnv` hybrid module (`impl = "host"`), bound to Rust by the
 * generated `nativeview_system_env::export_system_env_web_host!` wasm-bindgen glue and type-checked
 * against the generated `HybridSystemEnvHost` (`web_host_js_typecheck`,
 * [INV:web-host-generated-bindings]).
 *
 * The theme comes from `matchMedia` (color scheme, contrast / forced colors, reduced motion and
 * transparency), `devicePixelRatio` and a hidden font-size probe (browser text zoom, Safari's
 * `-apple-system-body` Dynamic Type); the locale from `navigator.language` and `Intl`. The host
 * watches all of them from creation until `dispose()`: media-query `change` listeners, a DPR query
 * `(resolution: <dpr>dppx)` re-armed on every DPR change (plus a `resize` fallback, since Blink does
 * not fire it for emulated DPR), a `ResizeObserver` on the font probe and `languagechange`, and
 * emits `themeChanged` / `localeChanged` with fresh snapshots.
 */

/** @typedef {import('../ts/system_env_hybrid.generated.ts').HybridSystemEnvHost} HybridSystemEnvHost */
/** @typedef {import('../ts/system_env_hybrid.generated.ts').HybridSystemEnvEvents} HybridSystemEnvEvents */
/** @typedef {import('../ts/system_env_hybrid.generated.ts').RawThemeSnapshot} RawThemeSnapshot */
/** @typedef {import('../ts/system_env_hybrid.generated.ts').LocaleSnapshot} LocaleSnapshot */
/** @typedef {import('../ts/system_env_hybrid.generated.ts').RawColorScheme} RawColorScheme */
/** @typedef {import('../ts/system_env_hybrid.generated.ts').RawContrastLevel} RawContrastLevel */
/** @typedef {import('../ts/system_env_hybrid.generated.ts').TextDirection} TextDirection */

/** Media queries, in the order of their flag bits. */
const QUERIES = [
  '(prefers-color-scheme: dark)',
  '(prefers-contrast: more)',
  '(prefers-reduced-motion: reduce)',
  '(prefers-reduced-transparency: reduce)',
  '(forced-colors: active)',
];
const DARK = 1 << 0;
const CONTRAST_MORE = 1 << 1;
const REDUCED_MOTION = 1 << 2;
const REDUCED_TRANSPARENCY = 1 << 3;
const FORCED_COLORS = 1 << 4;

/** @type {RawColorScheme} */
const SCHEME_LIGHT = 1;
/** @type {RawColorScheme} */
const SCHEME_DARK = 2;
/** @type {RawContrastLevel} */
const CONTRAST_STANDARD = 0;
/** @type {RawContrastLevel} */
const CONTRAST_HIGH = 1;
/** @type {TextDirection} */
const LTR = 0;
/** @type {TextDirection} */
const RTL = 1;

/** The browser exposes no accent color: the system blue every other leaf defaults to. */
const ACCENT_RGBA = 0x007a_ffff;
/** Languages written right to left, when `Intl.Locale` text info is unavailable. */
const RTL_LANGUAGES = new Set(['ar', 'he', 'iw', 'fa', 'ur', 'ps', 'yi', 'dv']);
const FONT_PROBE_CSS =
  'all:initial;position:fixed;visibility:hidden;pointer-events:none;left:-9999px;top:0;overflow:hidden;height:1px;width:1em;';

const hasWindow = () => typeof window !== 'undefined';
const hasMatchMedia = () => hasWindow() && typeof window.matchMedia === 'function';

/** @param {string} query */
function matches(query) {
  try {
    return window.matchMedia(query).matches;
  } catch (_) {
    return false;
  }
}

function mediaFlags() {
  if (!hasMatchMedia()) return 0;
  let bits = 0;
  for (let i = 0; i < QUERIES.length; i++) if (matches(/** @type {string} */ (QUERIES[i]))) bits |= 1 << i;
  return bits;
}

function devicePixelRatio() {
  const d = hasWindow() ? Number(window.devicePixelRatio) : 1;
  return Number.isFinite(d) && d > 0 ? d : 1;
}

/** `clamp_font_scale_x1000` of the Rust module crate: `[0.5, 3.5]×`, `1.0×` for junk. */
/** @param {number} scale */
function fontScaleX1000(scale) {
  if (!Number.isFinite(scale) || scale <= 0) return 1000;
  return Math.round(Math.min(3.5, Math.max(0.5, scale)) * 1000);
}

/** @param {number} dpr */
function scaleFactorX100(dpr) {
  return Math.min(0xffff, Math.max(1, Math.round(dpr * 100)));
}

function supportsAppleBodyFont() {
  try {
    return typeof CSS !== 'undefined' && typeof CSS.supports === 'function' && CSS.supports('font', '-apple-system-body');
  } catch (_) {
    return false;
  }
}

/** `-apple-system-body` at the default Dynamic Type size: 17px on iOS / iPadOS, 13px on macOS. */
function appleBodyBasePx() {
  if (typeof navigator === 'undefined') return 17;
  const ua = navigator.userAgent || '';
  const ios = /iPhone|iPad|iPod/.test(ua) || (navigator.platform === 'MacIntel' && Number(navigator.maxTouchPoints) > 1);
  return ios ? 17 : 13;
}

/** @param {string} css */
function createFontProbe(css) {
  if (typeof document === 'undefined') return null;
  const parent = document.body || document.documentElement;
  if (!parent) return null;
  const el = document.createElement('div');
  el.setAttribute('aria-hidden', 'true');
  el.style.cssText = FONT_PROBE_CSS + css;
  parent.appendChild(el);
  return el;
}

/** @param {HTMLElement | null} el */
function probePx(el) {
  if (!el || typeof window.getComputedStyle !== 'function') return 0;
  const px = parseFloat(window.getComputedStyle(el).fontSize);
  return Number.isFinite(px) && px > 0 ? px : 0;
}

/**
 * The text scale: `font-size: medium` against 16px, overridden by `-apple-system-body` when that
 * deviates more from 1.0× (so a sub-100% browser font size survives on Safari).
 * @param {HTMLElement | null} medium
 * @param {HTMLElement | null} apple
 */
function fontScale(medium, apple) {
  const mediumPx = probePx(medium);
  let scale = mediumPx > 0 ? mediumPx / 16 : 1;
  const applePx = probePx(apple);
  if (applePx > 0) {
    const appleScale = applePx / appleBodyBasePx();
    const deviates = Math.abs(appleScale - 1) > 0.01;
    if (deviates && (Math.abs(scale - 1) <= 0.01 || Math.abs(appleScale - 1) > Math.abs(scale - 1))) scale = appleScale;
  }
  return scale;
}

/**
 * Normalized locale of a BCP-47 tag: lowercase language, uppercase region, `language-region`.
 * @param {string} raw
 * @returns {{ language: string, region: string, direction: TextDirection }}
 */
function parseTag(raw) {
  let language = 'en';
  let region = '';
  /** @type {Intl.Locale | null} */
  let locale = null;
  try {
    locale = new Intl.Locale(raw);
    language = locale.language.toLowerCase() || 'en';
    region = (locale.region ?? '').toUpperCase();
  } catch (_) {
    const parts = raw.split(/[-_.@]/).filter(Boolean);
    language = (parts[0] ?? 'en').toLowerCase();
    region = (parts.slice(1).find((p) => /^([A-Za-z]{2}|\d{3})$/.test(p)) ?? '').toUpperCase();
  }
  return { language, region, direction: textDirection(locale, language) };
}

/**
 * @param {Intl.Locale | null} locale
 * @param {string} language
 * @returns {TextDirection}
 */
function textDirection(locale, language) {
  /** @type {{ getTextInfo?: () => { direction?: string }, textInfo?: { direction?: string } } | null} */
  const info = /** @type {any} */ (locale);
  try {
    const dir = info?.getTextInfo?.().direction ?? info?.textInfo?.direction;
    if (dir === 'rtl') return RTL;
    if (dir === 'ltr') return LTR;
  } catch (_) {}
  return RTL_LANGUAGES.has(language) ? RTL : LTR;
}

/** @returns {LocaleSnapshot} */
function locale() {
  const raw = typeof navigator !== 'undefined' && typeof navigator.language === 'string' && navigator.language ? navigator.language : 'en-US';
  const { language, region, direction } = parseTag(raw);
  let timezone = 'UTC';
  let uses24hClock = false;
  try {
    timezone = Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
    const hours = Intl.DateTimeFormat(undefined, { hour: 'numeric' }).resolvedOptions();
    uses24hClock = hours.hourCycle === 'h23' || hours.hourCycle === 'h24' || hours.hour12 === false;
  } catch (_) {}
  return { tag: region ? `${language}-${region}` : language, language, region, textDirection: direction, uses24hClock, timezone };
}

/** @implements {HybridSystemEnvHost} */
class WebSystemEnvHost {
  /** @param {HybridSystemEnvEvents | undefined} events */
  constructor(events) {
    this.events = events;
    this.disposed = false;
    /** @type {MediaQueryList[]} */
    this.mqls = [];
    /** @type {MediaQueryList | null} */
    this.dprMql = null;
    this.lastDpr = devicePixelRatio();
    this.mediumProbe = createFontProbe('font-size:medium;');
    this.appleProbe = this.mediumProbe && supportsAppleBodyFont() ? createFontProbe('font:-apple-system-body;') : null;
    this.lastFontX1000 = fontScaleX1000(fontScale(this.mediumProbe, this.appleProbe));
    /** @type {ResizeObserver | null} */
    this.fontObserver = null;

    this.onMedia = () => this.emitTheme();
    this.onDprChange = () => this.dprChanged();
    this.onResize = () => {
      if (devicePixelRatio() !== this.lastDpr) this.dprChanged();
      else if (!this.fontObserver) this.pollFontScale();
    };
    this.onLanguage = () => this.emitLocale();

    if (hasMatchMedia()) {
      for (const q of QUERIES) {
        try {
          const mql = window.matchMedia(q);
          mql.addEventListener('change', this.onMedia);
          this.mqls.push(mql);
        } catch (_) {}
      }
      this.armDpr();
    }
    if (hasWindow() && typeof window.addEventListener === 'function') {
      window.addEventListener('resize', this.onResize);
      window.addEventListener('languagechange', this.onLanguage);
    }
    if (this.mediumProbe && typeof ResizeObserver === 'function') {
      try {
        this.fontObserver = new ResizeObserver(() => this.pollFontScale());
        this.fontObserver.observe(this.mediumProbe);
        if (this.appleProbe) this.fontObserver.observe(this.appleProbe);
      } catch (_) {
        this.fontObserver = null;
      }
    }
  }

  /** Listens on `(resolution: <current dpr>dppx)`, which stops matching when the DPR changes. */
  armDpr() {
    this.dprMql?.removeEventListener('change', this.onDprChange);
    this.dprMql = null;
    this.lastDpr = devicePixelRatio();
    if (this.disposed || !hasMatchMedia()) return;
    try {
      this.dprMql = window.matchMedia(`(resolution: ${this.lastDpr}dppx)`);
      this.dprMql.addEventListener('change', this.onDprChange);
    } catch (_) {
      this.dprMql = null;
    }
  }

  dprChanged() {
    if (this.disposed) return;
    this.armDpr();
    this.lastFontX1000 = fontScaleX1000(fontScale(this.mediumProbe, this.appleProbe));
    this.emitTheme();
  }

  pollFontScale() {
    if (this.disposed) return;
    const next = fontScaleX1000(fontScale(this.mediumProbe, this.appleProbe));
    if (next === this.lastFontX1000) return;
    this.lastFontX1000 = next;
    this.emitTheme();
  }

  emitTheme() {
    if (!this.disposed) this.events?.themeChanged(this.getTheme());
  }

  emitLocale() {
    if (!this.disposed) this.events?.localeChanged(this.getLocale());
  }

  /** @returns {RawThemeSnapshot} */
  getTheme() {
    const flags = mediaFlags();
    return {
      colorScheme: flags & DARK ? SCHEME_DARK : SCHEME_LIGHT,
      contrast: flags & (CONTRAST_MORE | FORCED_COLORS) ? CONTRAST_HIGH : CONTRAST_STANDARD,
      reducedMotion: (flags & REDUCED_MOTION) !== 0,
      reducedTransparency: (flags & REDUCED_TRANSPARENCY) !== 0,
      accentRgba: ACCENT_RGBA,
      fontScaleX1000: fontScaleX1000(fontScale(this.mediumProbe, this.appleProbe)),
      scaleFactorX100: scaleFactorX100(devicePixelRatio()),
    };
  }

  getLocale() {
    return locale();
  }

  dispose() {
    this.disposed = true;
    for (const mql of this.mqls) mql.removeEventListener('change', this.onMedia);
    this.mqls = [];
    this.dprMql?.removeEventListener('change', this.onDprChange);
    this.dprMql = null;
    if (hasWindow() && typeof window.removeEventListener === 'function') {
      window.removeEventListener('resize', this.onResize);
      window.removeEventListener('languagechange', this.onLanguage);
    }
    this.fontObserver?.disconnect();
    this.fontObserver = null;
    this.mediumProbe?.remove();
    this.appleProbe?.remove();
    this.mediumProbe = null;
    this.appleProbe = null;
  }
}

/** @type {import('../ts/system_env_hybrid.generated.ts').CreateSystemEnvHost} */
export const createSystemEnvHost = (events) => new WebSystemEnvHost(events);

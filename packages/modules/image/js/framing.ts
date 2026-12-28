import { NvImageResponsivePolicy } from '../ts/nv_image_responsive_policy.generated.ts';

/** Wire discriminants matching `nativeview_media_fit::ImageFit`. */
export const NvImageFit = Object.freeze({
  COVER: 0,
  CONTAIN: 1,
  FILL: 2,
  NONE: 3,
  SCALE_DOWN: 4,
} as const);

/** Wire discriminants matching `nativeview_media_fit::ImageSampling`. */
export const NvImageSampling = Object.freeze({
  AUTO: 0,
  NEAREST: 1,
  LINEAR: 2,
  HIGH: 3,
} as const);

export type ImageFitToken = 'cover' | 'contain' | 'fill' | 'none' | 'scale-down';
export type ImageFitInput = number | ImageFitToken;

export type ImageSamplingToken = 'auto' | 'nearest' | 'linear' | 'high';
export type ImageSamplingInput = number | ImageSamplingToken;

/** Parses either a numeric `NvImageFit` discriminant or CSS `object-fit` token. */
export function parseImageFitInput(input: ImageFitInput | null | undefined): number {
  if (typeof input === 'number') {
    return input >= NvImageFit.COVER && input <= NvImageFit.SCALE_DOWN
      ? input
      : NvImageFit.COVER;
  }
  if (typeof input === 'string') {
    switch (input.trim().toLowerCase()) {
      case 'contain':
        return NvImageFit.CONTAIN;
      case 'fill':
        return NvImageFit.FILL;
      case 'none':
        return NvImageFit.NONE;
      case 'scale-down':
      case 'scale_down':
        return NvImageFit.SCALE_DOWN;
      case 'cover':
      default:
        return NvImageFit.COVER;
    }
  }
  return NvImageFit.COVER;
}

/** CSS `object-fit` keyword for `fit`. */
export function imageFitCss(fit: number): ImageFitToken {
  switch (fit) {
    case NvImageFit.CONTAIN:
      return 'contain';
    case NvImageFit.FILL:
      return 'fill';
    case NvImageFit.NONE:
      return 'none';
    case NvImageFit.SCALE_DOWN:
      return 'scale-down';
    case NvImageFit.COVER:
    default:
      return 'cover';
  }
}

/** Parses either a numeric `NvImageSampling` discriminant or sampling token. */
export function parseImageSamplingInput(input: ImageSamplingInput | null | undefined): number {
  if (typeof input === 'number') {
    return input >= NvImageSampling.AUTO && input <= NvImageSampling.HIGH
      ? input
      : NvImageSampling.AUTO;
  }
  if (typeof input === 'string') {
    switch (input.trim().toLowerCase()) {
      case 'nearest':
      case 'pixelated':
        return NvImageSampling.NEAREST;
      case 'linear':
        return NvImageSampling.LINEAR;
      case 'high':
        return NvImageSampling.HIGH;
      case 'auto':
      default:
        return NvImageSampling.AUTO;
    }
  }
  return NvImageSampling.AUTO;
}

/** CSS `image-rendering` value for `sampling`. */
export function imageSamplingCss(sampling: number): string {
  return sampling === NvImageSampling.NEAREST ? 'pixelated' : 'auto';
}

/**
 * Resolves and sanitizes an image URL for `<img src>`, mapping `asset://<rel>` to `assets/<rel>`
 * and rejecting dangerous schemes (`javascript:`, `vbscript:`, `data:text/html`).
 */
export function resolveImageUrl(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const lower = trimmed.toLowerCase();
  if (lower.startsWith('asset://')) {
    const rel = trimmed.slice('asset://'.length).replace(/^\/+/, '');
    if (!rel || rel.includes('..')) return null;
    return `assets/${rel}`;
  }
  if (
    lower.startsWith('https://') ||
    lower.startsWith('http://') ||
    lower.startsWith('blob:') ||
    lower.startsWith('/') ||
    lower.startsWith('./') ||
    lower.startsWith('../')
  ) {
    return trimmed;
  }
  if (lower.startsWith('data:image/')) {
    return trimmed;
  }
  if (!trimmed.includes(':')) {
    return trimmed;
  }
  return null;
}

/** Sniffs a MIME type for inline encoded image bytes (`png`, `jpeg`, `webp`, `gif`, `avif`). */
export function sniffImageMime(bytes: Uint8Array): string {
  if (bytes.length >= 8 && bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47) {
    return 'image/png';
  }
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) {
    return 'image/jpeg';
  }
  if (
    bytes.length >= 12 &&
    bytes[0] === 0x52 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x46 &&
    bytes[8] === 0x57 &&
    bytes[9] === 0x45 &&
    bytes[10] === 0x42 &&
    bytes[11] === 0x50
  ) {
    return 'image/webp';
  }
  if (bytes.length >= 6 && bytes[0] === 0x47 && bytes[1] === 0x49 && bytes[2] === 0x46) {
    return 'image/gif';
  }
  if (
    bytes.length >= 12 &&
    bytes[4] === 0x66 &&
    bytes[5] === 0x74 &&
    bytes[6] === 0x79 &&
    bytes[7] === 0x70 &&
    bytes[8] === 0x61 &&
    bytes[9] === 0x76 &&
    bytes[10] === 0x69 &&
    (bytes[11] === 0x66 || bytes[11] === 0x73)
  ) {
    return 'image/avif';
  }
  return 'application/octet-stream';
}

const MAX_IMAGE_SRCSET_BYTES = NvImageResponsivePolicy.maxImageSrcsetBytes;
const MAX_IMAGE_SIZES_BYTES = NvImageResponsivePolicy.maxImageSizesAttrBytes;
const MAX_IMAGE_URL_BYTES = NvImageResponsivePolicy.maxImageResponsiveUrlBytes;
const MAX_PLACEHOLDER_URI_BYTES = MAX_IMAGE_URL_BYTES;

function utf8ByteLen(s: string): number {
  let bytes = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c <= 0x7f) bytes += 1;
    else if (c <= 0x7ff) bytes += 2;
    else if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
      bytes += 4;
      i++;
    } else bytes += 3;
  }
  return bytes;
}

const SAFE_DATA_RASTER_PREFIX_RE =
  /^data:image\/(?:png|jpeg|jpg|webp|avif|gif|bmp|x-icon|vnd\.microsoft\.icon);base64,/i;

function isStrictBase64(payload: string): boolean {
  if (!payload || payload.length % 4 !== 0) return false;
  return /^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/.test(payload);
}

/** Validates a safe raster placeholder URI (strictly rejecting SVG/HTML/non-base64/invalid base64). */
export function validatePlaceholderUrl(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed || utf8ByteLen(trimmed) > MAX_PLACEHOLDER_URI_BYTES) return null;
  if (trimmed.toLowerCase().startsWith('data:')) {
    const match = SAFE_DATA_RASTER_PREFIX_RE.exec(trimmed);
    if (!match) return null;
    return isStrictBase64(trimmed.slice(match[0].length)) ? trimmed : null;
  }
  if (utf8ByteLen(trimmed) > MAX_IMAGE_URL_BYTES) return null;
  return resolveImageUrl(trimmed);
}

function isValidCandidateUrl(url: string): boolean {
  if (!url || utf8ByteLen(url) > MAX_IMAGE_URL_BYTES) return false;
  const isData = url.slice(0, 5).toLowerCase() === 'data:';
  let commas = 0;
  for (let i = 0; i < url.length; i++) {
    const c = url.charCodeAt(i);
    if (c <= 0x20 || c === 0x7f) return false;
    if (c === 0x2c) {
      if (!isData || commas >= 1) return false;
      commas++;
    }
  }
  return true;
}

/**
 * HTML §4.8.4.2.1 `srcset` tokenizer & sanitizer matching Rust's `sanitize_srcset_with`:
 * - Enforces `MAX_IMAGE_SRCSET_BYTES` (64 KiB) and `MAX_IMAGE_URL_BYTES` (256 KiB UTF-8)
 * - Skips individual malformed, duplicate, mixed-family, oversized, or unsafe candidates
 * - Commits descriptor family/dedup state ONLY after URL validation succeeds.
 */
export function sanitizeSrcset(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const s = raw.trim();
  if (!s || utf8ByteLen(s) > MAX_IMAGE_SRCSET_BYTES) return null;
  const isWs = (ch: string) => ch === ' ' || ch === '\t' || ch === '\n' || ch === '\r' || ch === '\f';
  const out: string[] = [];
  let outBytes = 0;
  let family: 'w' | 'x' | null = null;
  const seenW = new Set<number>();
  const seenX = new Set<number>();
  let i = 0;
  while (i < s.length) {
    while (i < s.length && (isWs(s[i]!) || s[i] === ',')) i++;
    if (i >= s.length) break;
    const urlStart = i;
    const isData = s.slice(i, i + 5).toLowerCase() === 'data:';
    let sawDataComma = false;
    while (i < s.length && !isWs(s[i]!)) {
      if (s[i] === ',') {
        if (isData && !sawDataComma) {
          sawDataComma = true;
          i++;
          continue;
        }
        break;
      }
      i++;
    }
    const urlRaw = s.slice(urlStart, i);
    let descRaw = '';
    if (i < s.length && s[i] === ',') {
      i++;
    } else {
      while (i < s.length && isWs(s[i]!)) i++;
      if (i < s.length && s[i] === ',') {
        i++;
      } else if (i < s.length) {
        const descStart = i;
        while (i < s.length && s[i] !== ',') i++;
        descRaw = s.slice(descStart, i).trim();
        if (i < s.length && s[i] === ',') i++;
      }
    }
    if (!isValidCandidateUrl(urlRaw)) continue;
    let candFam: 'w' | 'x';
    let candKey: number;
    let formattedDesc = '';
    if (!descRaw) {
      candFam = 'x';
      candKey = 100;
    } else if (/^\d+w$/.test(descRaw)) {
      const w = Number(descRaw.slice(0, -1));
      if (!Number.isSafeInteger(w) || w <= 0 || w > 65535) continue;
      candFam = 'w';
      candKey = w;
      formattedDesc = ` ${w}w`;
    } else if (/^(?:\d+(?:\.\d+)?|\.\d+)x$/.test(descRaw)) {
      const d = Math.fround(Number(descRaw.slice(0, -1)));
      const key = Math.round(d * 100);
      if (!Number.isFinite(d) || d <= 0 || key <= 0) continue;
      const whole = Math.floor(key / 100);
      const frac = key % 100;
      candFam = 'x';
      candKey = key;
      formattedDesc =
        frac === 0
          ? ` ${whole}x`
          : frac % 10 === 0
            ? ` ${whole}.${frac / 10}x`
            : ` ${whole}.${String(frac).padStart(2, '0')}x`;
    } else {
      continue;
    }
    if (family !== null && family !== candFam) continue;
    if (candFam === 'w' ? seenW.has(candKey) : seenX.has(candKey)) continue;
    const safeUrl = isData ? validatePlaceholderUrl(urlRaw) : resolveImageUrl(urlRaw);
    if (!safeUrl || !isValidCandidateUrl(safeUrl)) continue;
    const item = `${safeUrl}${formattedDesc}`;
    const added = (out.length === 0 ? 0 : 2) + utf8ByteLen(item);
    if (outBytes + added > MAX_IMAGE_SRCSET_BYTES) break;
    family = candFam;
    if (candFam === 'w') seenW.add(candKey);
    else seenX.add(candKey);
    out.push(item);
    outBytes += added;
  }
  return out.length > 0 ? out.join(', ') : null;
}

/** Validates a CSS `sizes` attribute string against control characters and `MAX_IMAGE_SIZES_BYTES`. */
export function validateSizes(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed || utf8ByteLen(trimmed) > MAX_IMAGE_SIZES_BYTES) return null;
  for (let i = 0; i < trimmed.length; i++) {
    const c = trimmed.charCodeAt(i);
    if (c < 0x20 || c === 0x7f || c === 0x3b || c === 0x3c || c === 0x3e) return null;
  }
  return trimmed;
}

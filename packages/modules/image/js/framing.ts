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

/** Sniffs a MIME type for inline encoded image bytes (`png`, `jpeg`, `webp`, `gif`). */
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
  return 'application/octet-stream';
}

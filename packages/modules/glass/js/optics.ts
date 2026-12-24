import { NvGlassOpticsPolicy } from '../ts/nv_glass_optics_policy.generated.ts';
import { NvGlassPolicy } from '../ts/nv_glass_policy.generated.ts';
import { NvGlassVariant } from '../ts/nv_glass_tables.generated.ts';

export type GlassVariantInput = number | 'regular' | 'clear' | 'tinted' | 'container';

export interface GlassOptics {
  readonly blurSigma: number;
  readonly saturation: number;
  readonly brightness: number;
  readonly refraction: number;
  readonly displacementPx: number;
  readonly specular: number;
  readonly baseTintAlpha: number;
}

export interface GlassOptions {
  readonly variant?: GlassVariantInput;
  readonly tint?: string | null;
  readonly blurRadius?: number | null;
  readonly cornerRadius?: number;
  readonly continuousCorners?: boolean;
  readonly refraction?: number;
  readonly specular?: number;
  readonly interactive?: boolean;
  readonly mergeGroup?: number;
  readonly mergeSpacing?: number;
  readonly opacity?: number;
}

export interface ResolvedGlassStyle {
  readonly isContainer: boolean;
  readonly backdropFilter: string;
  readonly backgroundColor: string;
  readonly borderRadius: string;
  readonly boxShadow: string;
  readonly isolation: string;
  readonly opacity: string;
}

export function parseGlassVariant(value: GlassVariantInput | string | null | undefined): number {
  if (typeof value === 'number' && Number.isFinite(value)) {
    const v = value | 0;
    if (v >= NvGlassVariant.REGULAR && v <= NvGlassVariant.CONTAINER) return v;
    return NvGlassVariant.REGULAR;
  }
  if (typeof value === 'string') {
    const lower = value.trim().toLowerCase();
    if (lower === 'clear' || lower === '1') return NvGlassVariant.CLEAR;
    if (lower === 'tinted' || lower === '2') return NvGlassVariant.TINTED;
    if (lower === 'container' || lower === '3') return NvGlassVariant.CONTAINER;
  }
  return NvGlassVariant.REGULAR;
}

export function encodeGlassFlags(interactive: boolean, continuousCorners: boolean): number {
  let flags = 0;
  if (interactive) flags |= NvGlassPolicy.glassFlagInteractive;
  if (continuousCorners) flags |= NvGlassPolicy.glassFlagContinuousCorners;
  return flags;
}

export function sanitizeMergeSpacing(raw: number | null | undefined): number {
  if (raw === null || raw === undefined || !Number.isFinite(raw) || raw < 0) {
    return NvGlassPolicy.glassDefaultMergeSpacingPx;
  }
  return Math.min(raw, NvGlassPolicy.glassMaxMergeSpacingPx);
}

function sanitizeUnit(raw: number | undefined, fallback: number): number {
  if (raw === undefined || !Number.isFinite(raw) || raw < 0) return fallback;
  return Math.min(1, Math.max(0, raw));
}

export function resolveGlassOptics(
  variantInput: GlassVariantInput | null | undefined,
  refractionOverride?: number,
  specularOverride?: number,
  interactive = false,
  blurRadiusOverride?: number | null,
): GlassOptics {
  const variant = parseGlassVariant(variantInput);
  if (variant === NvGlassVariant.CONTAINER) {
    return {
      blurSigma: 0,
      saturation: 1,
      brightness: 1,
      refraction: 0,
      displacementPx: 0,
      specular: 0,
      baseTintAlpha: 0,
    };
  }

  let defBlur: number;
  let defSat: number;
  let defRef: number;
  let defSpec: number;
  let wash: number;

  if (variant === NvGlassVariant.CLEAR) {
    defBlur = NvGlassOpticsPolicy.glassClearBlurPx;
    defSat = NvGlassOpticsPolicy.glassClearSaturationPct / 100;
    defRef = NvGlassOpticsPolicy.glassClearRefractionPct / 100;
    defSpec = NvGlassOpticsPolicy.glassClearSpecularPct / 100;
    wash = 0.06;
  } else if (variant === NvGlassVariant.TINTED) {
    defBlur = NvGlassOpticsPolicy.glassTintedBlurPx;
    defSat = NvGlassOpticsPolicy.glassTintedSaturationPct / 100;
    defRef = NvGlassOpticsPolicy.glassTintedRefractionPct / 100;
    defSpec = NvGlassOpticsPolicy.glassTintedSpecularPct / 100;
    wash = 0.26;
  } else {
    defBlur = NvGlassOpticsPolicy.glassRegularBlurPx;
    defSat = NvGlassOpticsPolicy.glassRegularSaturationPct / 100;
    defRef = NvGlassOpticsPolicy.glassRegularRefractionPct / 100;
    defSpec = NvGlassOpticsPolicy.glassRegularSpecularPct / 100;
    wash = 0.14;
  }

  const blurSigma =
    blurRadiusOverride !== null &&
    blurRadiusOverride !== undefined &&
    Number.isFinite(blurRadiusOverride) &&
    blurRadiusOverride >= 0
      ? blurRadiusOverride
      : defBlur;
  const refraction = sanitizeUnit(refractionOverride, defRef);
  const baseSpec = sanitizeUnit(specularOverride, defSpec);
  const specular = Math.min(1, baseSpec + (interactive ? 0.1 : 0));

  return {
    blurSigma,
    saturation: defSat,
    brightness: interactive ? 1.07 : 1.04,
    refraction,
    displacementPx: refraction * NvGlassOpticsPolicy.glassMaxDisplacementPx,
    specular,
    baseTintAlpha: wash,
  };
}

export function computeGlassStyles(options: GlassOptions): ResolvedGlassStyle {
  const variant = parseGlassVariant(options.variant);
  const opacity =
    options.opacity !== undefined && Number.isFinite(options.opacity)
      ? Math.min(1, Math.max(0, options.opacity))
      : 1;

  if (variant === NvGlassVariant.CONTAINER) {
    return {
      isContainer: true,
      backdropFilter: 'none',
      backgroundColor: 'transparent',
      borderRadius: '',
      boxShadow: 'none',
      isolation: 'isolate',
      opacity: String(opacity),
    };
  }

  const interactive = Boolean(options.interactive);
  const optics = resolveGlassOptics(
    variant,
    options.refraction,
    options.specular,
    interactive,
    options.blurRadius,
  );

  const filters: string[] = [];
  if (optics.blurSigma > 0.01) {
    filters.push(`blur(${optics.blurSigma.toFixed(2)}px)`);
  }
  if (Math.abs(optics.saturation - 1) > 0.01) {
    filters.push(`saturate(${optics.saturation.toFixed(2)})`);
  }
  if (Math.abs(optics.brightness - 1) > 0.005) {
    filters.push(`brightness(${optics.brightness.toFixed(2)})`);
  }

  const tint = options.tint && options.tint.trim().length > 0 ? options.tint.trim() : null;
  const backgroundColor =
    tint !== null
      ? tint
      : variant === NvGlassVariant.TINTED
        ? 'rgba(241, 245, 249, 0.25)'
        : `rgba(255, 255, 255, ${optics.baseTintAlpha.toFixed(3)})`;

  const cornerRadius =
    options.cornerRadius !== undefined && Number.isFinite(options.cornerRadius) && options.cornerRadius >= 0
      ? `${options.cornerRadius}px`
      : '16px';

  const keyAlpha = Math.min(0.92, 0.68 * optics.specular).toFixed(3);
  const fillAlpha = Math.min(0.72, 0.36 * optics.specular).toFixed(3);
  const boxShadow =
    optics.specular > 0.01
      ? `inset 0 1px 0 rgba(255, 255, 255, ${keyAlpha}), inset 0 -1px 0 rgba(255, 255, 255, ${fillAlpha}), 0 0 0 1px rgba(255, 255, 255, ${(0.22 * optics.specular).toFixed(3)})`
      : 'none';

  return {
    isContainer: false,
    backdropFilter: filters.length > 0 ? filters.join(' ') : 'none',
    backgroundColor,
    borderRadius: cornerRadius,
    boxShadow,
    isolation: 'isolate',
    opacity: String(opacity),
  };
}

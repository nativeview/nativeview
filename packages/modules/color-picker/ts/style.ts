import { NvColorPickerPolicy } from './nv_color_picker_policy.generated.ts';

export interface NvColorPickerStyle {
  readonly defaultWidthPx: number;
  readonly defaultHeightPx: number;
  readonly cornerRadiusPx: number;
  readonly borderWidthPx: number;
  readonly checkerSizePx: number;
  readonly disabledOpacity: number;
  readonly borderRgba: number;
  readonly surfaceRgba: number;
  readonly textRgba: number;
  readonly checkerLightRgba: number;
  readonly checkerDarkRgba: number;
}

/** Resolves default light/dark color picker geometry and palette from `NvColorPickerPolicy`. */
export function resolveColorPickerPolicyStyle(dark = false): NvColorPickerStyle {
  const idx = dark ? 1 : 0;
  return {
    defaultWidthPx: NvColorPickerPolicy.colorPickerDefaultWidthPx,
    defaultHeightPx: NvColorPickerPolicy.colorPickerDefaultHeightPx,
    cornerRadiusPx: NvColorPickerPolicy.colorPickerCornerRadiusPx,
    borderWidthPx: NvColorPickerPolicy.colorPickerBorderWidthPx,
    checkerSizePx: NvColorPickerPolicy.colorPickerCheckerSizePx,
    disabledOpacity: NvColorPickerPolicy.colorPickerDisabledAlphaPct / 100,
    borderRgba: NvColorPickerPolicy.colorPickerBorderRgba[idx]!,
    surfaceRgba: NvColorPickerPolicy.colorPickerSurfaceRgba[idx]!,
    textRgba: NvColorPickerPolicy.colorPickerTextRgba[idx]!,
    checkerLightRgba: NvColorPickerPolicy.colorPickerCheckerLightRgba[idx]!,
    checkerDarkRgba: NvColorPickerPolicy.colorPickerCheckerDarkRgba[idx]!,
  };
}

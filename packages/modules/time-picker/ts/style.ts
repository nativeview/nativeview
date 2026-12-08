import { NvTimePickerPolicy } from './nv_time_picker_policy.generated.ts';

export interface TimePickerPolicyStyle {
  readonly defaultWidthPx: number;
  readonly defaultHeightPx: number;
  readonly minWidthPx: number;
  readonly cornerRadiusPx: number;
  readonly borderWidthPx: number;
  readonly paddingXPx: number;
  readonly iconSizePx: number;
  readonly disabledOpacity: number;
  readonly surfaceRgba: number;
  readonly borderRgba: number;
  readonly textRgba: number;
  readonly placeholderRgba: number;
  readonly iconRgba: number;
  readonly tintRgba: number;
}

export function resolveTimePickerPolicyStyle(dark: boolean): TimePickerPolicyStyle {
  const idx = dark ? 1 : 0;
  return {
    defaultWidthPx: NvTimePickerPolicy.timePickerDefaultWidthPx,
    defaultHeightPx: NvTimePickerPolicy.timePickerDefaultHeightPx,
    minWidthPx: NvTimePickerPolicy.timePickerMinWidthPx,
    cornerRadiusPx: NvTimePickerPolicy.timePickerCornerRadiusPx,
    borderWidthPx: NvTimePickerPolicy.timePickerBorderWidthPx,
    paddingXPx: NvTimePickerPolicy.timePickerPaddingXPx,
    iconSizePx: NvTimePickerPolicy.timePickerIconSizePx,
    disabledOpacity: NvTimePickerPolicy.timePickerDisabledAlphaPct / 100,
    surfaceRgba: NvTimePickerPolicy.timePickerSurfaceRgba[idx]!,
    borderRgba: NvTimePickerPolicy.timePickerBorderRgba[idx]!,
    textRgba: NvTimePickerPolicy.timePickerTextRgba[idx]!,
    placeholderRgba: NvTimePickerPolicy.timePickerPlaceholderRgba[idx]!,
    iconRgba: NvTimePickerPolicy.timePickerIconRgba[idx]!,
    tintRgba: NvTimePickerPolicy.timePickerTintRgba[idx]!,
  };
}

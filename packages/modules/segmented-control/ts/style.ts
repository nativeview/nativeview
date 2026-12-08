import { NvSegmentedControlPolicy } from './nv_segmented_control_policy.generated.ts';

export interface NvSegmentedControlStyle {
  readonly defaultHeightPx: number;
  readonly minSegmentWidthPx: number;
  readonly segmentPaddingXPx: number;
  readonly outerRadiusPx: number;
  readonly pillRadiusPx: number;
  readonly innerInsetPx: number;
  readonly disabledOpacity: number;
  readonly trackRgba: number;
  readonly pillRgba: number;
  readonly borderRgba: number;
  readonly textRgba: number;
  readonly accentRgba: number;
}

/** Resolves default light/dark segmented control geometry and palette from `NvSegmentedControlPolicy`. */
export function resolveSegmentedControlPolicyStyle(dark = false): NvSegmentedControlStyle {
  const idx = dark ? 1 : 0;
  return {
    defaultHeightPx: NvSegmentedControlPolicy.segmentedControlDefaultHeightPx,
    minSegmentWidthPx: NvSegmentedControlPolicy.segmentedControlMinSegmentWidthPx,
    segmentPaddingXPx: NvSegmentedControlPolicy.segmentedControlSegmentPaddingXPx,
    outerRadiusPx: NvSegmentedControlPolicy.segmentedControlOuterRadiusPx,
    pillRadiusPx: NvSegmentedControlPolicy.segmentedControlPillRadiusPx,
    innerInsetPx: NvSegmentedControlPolicy.segmentedControlInnerInsetPx,
    disabledOpacity: NvSegmentedControlPolicy.segmentedControlDisabledAlphaPct / 100,
    trackRgba: NvSegmentedControlPolicy.segmentedControlTrackRgba[idx]!,
    pillRgba: NvSegmentedControlPolicy.segmentedControlPillRgba[idx]!,
    borderRgba: NvSegmentedControlPolicy.segmentedControlBorderRgba[idx]!,
    textRgba: NvSegmentedControlPolicy.segmentedControlTextRgba[idx]!,
    accentRgba: NvSegmentedControlPolicy.segmentedControlAccentRgba[idx]!,
  };
}

import { NvStepperPolicy } from './nv_stepper_policy.generated.ts';

export interface StepperPolicyStyle {
  readonly defaultWidthPx: number;
  readonly defaultHeightPx: number;
  readonly minWidthPx: number;
  readonly cornerRadiusPx: number;
  readonly borderWidthPx: number;
  readonly disabledOpacity: number;
  readonly surfaceRgba: number;
  readonly borderRgba: number;
  readonly dividerRgba: number;
  readonly glyphRgba: number;
  readonly accentRgba: number;
}

export function resolveStepperPolicyStyle(dark: boolean): StepperPolicyStyle {
  const idx = dark ? 1 : 0;
  return {
    defaultWidthPx: NvStepperPolicy.stepperDefaultWidthPx,
    defaultHeightPx: NvStepperPolicy.stepperDefaultHeightPx,
    minWidthPx: NvStepperPolicy.stepperMinWidthPx,
    cornerRadiusPx: NvStepperPolicy.stepperCornerRadiusPx,
    borderWidthPx: NvStepperPolicy.stepperBorderWidthPx,
    disabledOpacity: NvStepperPolicy.stepperDisabledAlphaPct / 100,
    surfaceRgba: NvStepperPolicy.stepperSurfaceRgba[idx]!,
    borderRgba: NvStepperPolicy.stepperBorderRgba[idx]!,
    dividerRgba: NvStepperPolicy.stepperDividerRgba[idx]!,
    glyphRgba: NvStepperPolicy.stepperGlyphRgba[idx]!,
    accentRgba: NvStepperPolicy.stepperAccentRgba[idx]!,
  };
}

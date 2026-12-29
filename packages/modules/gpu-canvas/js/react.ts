import {
  createNvCustomElementComponent,
  type NvReactCreateElement,
  type NvReactElementLike,
  type NvReactHostProps,
} from '@nativeview/host';
import {
  defineNvGpuCanvasElement,
  type NvGpuCanvasElement,
  type NvGpuCanvasProps,
} from './component.ts';

export type { NvReactCreateElement, NvReactElementLike };

export interface NvGpuCanvasReactProps
  extends NvGpuCanvasProps,
    NvReactHostProps<NvGpuCanvasElement> {}

/**
 * Zero-dependency typed React wrapper factory for `<nv-gpu-canvas>`.
 */
export function createNvGpuCanvasComponent(
  createElement: NvReactCreateElement,
  tagName = 'nv-gpu-canvas',
): (props: NvGpuCanvasReactProps) => NvReactElementLike {
  return createNvCustomElementComponent(
    createElement,
    tagName,
    'NvGpuCanvas',
    defineNvGpuCanvasElement,
    (props, attrs) => {
      if (props.surfaceId !== undefined) attrs['surface-id'] = String(props.surfaceId);
      if (props.frameRev !== undefined) attrs['frame-rev'] = String(props.frameRev);
      if (props.width !== undefined) attrs['width'] = String(props.width);
      if (props.height !== undefined) attrs['height'] = String(props.height);
    },
  );
}

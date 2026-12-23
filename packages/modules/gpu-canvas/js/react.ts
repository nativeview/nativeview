import {
  defineNvGpuCanvasElement,
  type NvGpuCanvasElement,
  type NvGpuCanvasProps,
} from './component.ts';

export type NvReactElementLike = {
  type: unknown;
  props: Record<string, unknown>;
  key?: string | number | null;
};

export type NvReactCreateElement = (
  type: string,
  props: Record<string, unknown> | null,
  ...children: unknown[]
) => NvReactElementLike;

export interface NvGpuCanvasReactProps extends NvGpuCanvasProps {
  className?: string;
  style?: Record<string, string | number>;
  ref?: ((el: NvGpuCanvasElement | null) => void) | { current: NvGpuCanvasElement | null };
  children?: unknown;
}

/**
 * Zero-dependency typed React wrapper factory for `<nv-gpu-canvas>`.
 */
export function createNvGpuCanvasComponent(
  createElement: NvReactCreateElement,
  tagName = 'nv-gpu-canvas',
): (props: NvGpuCanvasReactProps) => NvReactElementLike {
  defineNvGpuCanvasElement(tagName);
  return function NvGpuCanvas(props: NvGpuCanvasReactProps): NvReactElementLike {
    const attrs: Record<string, unknown> = {};
    if (props.surfaceId !== undefined) attrs['surface-id'] = String(props.surfaceId);
    if (props.frameRev !== undefined) attrs['frame-rev'] = String(props.frameRev);
    if (props.width !== undefined) attrs['width'] = String(props.width);
    if (props.height !== undefined) attrs['height'] = String(props.height);
    if (props.className !== undefined) attrs['className'] = props.className;
    if (props.style !== undefined) attrs['style'] = props.style;
    if (props.ref !== undefined) attrs['ref'] = props.ref;
    return createElement(tagName, attrs, props.children);
  };
}

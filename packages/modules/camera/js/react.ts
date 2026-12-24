import {
  defineNvCameraPreviewElement,
  type NvCameraPreviewElement,
  type NvCameraPreviewProps,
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

export interface NvCameraPreviewReactProps extends NvCameraPreviewProps {
  className?: string;
  style?: Record<string, string | number>;
  ref?:
    | ((el: NvCameraPreviewElement | null) => void)
    | { current: NvCameraPreviewElement | null };
  children?: unknown;
}

/**
 * Zero-dependency typed React wrapper factory for `<nv-camera-preview>`.
 */
export function createNvCameraPreviewComponent(
  createElement: NvReactCreateElement,
  tagName = 'nv-camera-preview',
): (props: NvCameraPreviewReactProps) => NvReactElementLike {
  defineNvCameraPreviewElement(tagName);
  return function NvCameraPreview(props: NvCameraPreviewReactProps): NvReactElementLike {
    const attrs: Record<string, unknown> = {};
    if (props.sessionId !== undefined) attrs['session-id'] = String(props.sessionId);
    if (props.fit !== undefined) attrs['fit'] = props.fit;
    if (props.mirror !== undefined) attrs['mirror'] = props.mirror;
    if (props.orientation !== undefined) attrs['orientation'] = props.orientation;
    if (props.className !== undefined) attrs['className'] = props.className;
    if (props.style !== undefined) attrs['style'] = props.style;
    if (props.ref !== undefined) attrs['ref'] = props.ref;
    return createElement(tagName, attrs, props.children);
  };
}

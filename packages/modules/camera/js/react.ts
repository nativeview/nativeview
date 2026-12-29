import {
  createNvCustomElementComponent,
  type NvReactCreateElement,
  type NvReactElementLike,
  type NvReactHostProps,
} from '@nativeview/host';
import {
  defineNvCameraPreviewElement,
  type NvCameraPreviewElement,
  type NvCameraPreviewProps,
} from './component.ts';

export type { NvReactCreateElement, NvReactElementLike };

export interface NvCameraPreviewReactProps
  extends NvCameraPreviewProps,
    NvReactHostProps<NvCameraPreviewElement> {}

/**
 * Zero-dependency typed React wrapper factory for `<nv-camera-preview>`.
 */
export function createNvCameraPreviewComponent(
  createElement: NvReactCreateElement,
  tagName = 'nv-camera-preview',
): (props: NvCameraPreviewReactProps) => NvReactElementLike {
  return createNvCustomElementComponent(
    createElement,
    tagName,
    'NvCameraPreview',
    defineNvCameraPreviewElement,
    (props, attrs) => {
      if (props.sessionId !== undefined) attrs['session-id'] = String(props.sessionId);
      if (props.fit !== undefined) attrs['fit'] = props.fit;
      if (props.mirror !== undefined) attrs['mirror'] = props.mirror;
      if (props.orientation !== undefined) attrs['orientation'] = props.orientation;
    },
  );
}

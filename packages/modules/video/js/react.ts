import {
  createNvCustomElementComponent,
  type NvReactCreateElement,
  type NvReactElementLike,
  type NvReactHostProps,
} from '@nativeview/host';
import { defineNvVideoElement, type NvVideoElement, type NvVideoProps } from './component.ts';

export type { NvReactCreateElement, NvReactElementLike };

export interface NvVideoReactProps extends NvVideoProps, NvReactHostProps<NvVideoElement> {}

/**
 * Zero-dependency typed React wrapper factory for `<nv-video>`.
 *
 * Pass `React.createElement` once (`const NvVideo = createNvVideoComponent(React.createElement)`),
 * then render `<NvVideo sessionId={sid} fit="cover" controls />` directly in React.
 */
export function createNvVideoComponent(
  createElement: NvReactCreateElement,
  tagName = 'nv-video',
): (props: NvVideoReactProps) => NvReactElementLike {
  return createNvCustomElementComponent(
    createElement,
    tagName,
    'NvVideo',
    defineNvVideoElement,
    (props, attrs) => {
      if (props.sessionId !== undefined) attrs['session-id'] = String(props.sessionId);
      if (props.fit !== undefined) attrs['fit'] = props.fit;
      if (props.controls !== undefined) attrs['controls'] = props.controls ? '' : 'false';
      if (props.posterUri !== undefined) attrs['poster-uri'] = props.posterUri;
      if (props.initialSrc !== undefined) attrs['initial-src'] = props.initialSrc;
    },
  );
}

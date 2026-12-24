import { defineNvVideoElement, type NvVideoElement, type NvVideoProps } from './component.ts';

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

export interface NvVideoReactProps extends NvVideoProps {
  className?: string;
  style?: Record<string, string | number>;
  ref?: ((el: NvVideoElement | null) => void) | { current: NvVideoElement | null };
  children?: unknown;
}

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
  defineNvVideoElement(tagName);
  return function NvVideo(props: NvVideoReactProps): NvReactElementLike {
    const attrs: Record<string, unknown> = {};
    if (props.sessionId !== undefined) attrs['session-id'] = String(props.sessionId);
    if (props.fit !== undefined) attrs['fit'] = props.fit;
    if (props.controls !== undefined) attrs['controls'] = props.controls ? '' : 'false';
    if (props.posterUri !== undefined) attrs['poster-uri'] = props.posterUri;
    if (props.initialSrc !== undefined) attrs['initial-src'] = props.initialSrc;
    if (props.className !== undefined) attrs['className'] = props.className;
    if (props.style !== undefined) attrs['style'] = props.style;
    if (props.ref !== undefined) attrs['ref'] = props.ref;
    return createElement(tagName, attrs, props.children);
  };
}

import {
  defineNvWebViewElement,
  type NvWebViewElement,
  type NvWebViewProps,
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

export interface NvWebViewReactProps extends NvWebViewProps {
  className?: string;
  style?: Record<string, string | number>;
  ref?: ((el: NvWebViewElement | null) => void) | { current: NvWebViewElement | null };
  children?: unknown;
}

/**
 * Zero-dependency typed React wrapper factory for `<nv-webview>`.
 */
export function createNvWebViewComponent(
  createElement: NvReactCreateElement,
  tagName = 'nv-webview',
): (props: NvWebViewReactProps) => NvReactElementLike {
  defineNvWebViewElement(tagName);
  return function NvWebView(props: NvWebViewReactProps): NvReactElementLike {
    const attrs: Record<string, unknown> = {};
    if (props.sessionId !== undefined) attrs['session-id'] = String(props.sessionId);
    if (props.scrollable !== undefined) attrs['scrollable'] = props.scrollable ? 'true' : 'false';
    if (props.initialUrl !== undefined) attrs['initial-url'] = props.initialUrl;
    if (props.className !== undefined) attrs['className'] = props.className;
    if (props.style !== undefined) attrs['style'] = props.style;
    if (props.ref !== undefined) attrs['ref'] = props.ref;
    return createElement(tagName, attrs, props.children);
  };
}

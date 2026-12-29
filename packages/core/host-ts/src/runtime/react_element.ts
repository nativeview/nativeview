/**
 * Zero-dependency React custom-element wrapper helpers shared across Light-DOM module elements
 * (`<nv-camera-preview>`, `<nv-gpu-canvas>`, `<nv-video>`).
 */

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

export interface NvReactHostPropsBase {
  className?: string | undefined;
  style?: Record<string, string | number> | undefined;
  ref?: unknown;
  children?: unknown;
}

export interface NvReactHostProps<TElement> extends NvReactHostPropsBase {
  ref?: (((el: TElement | null) => void) | { current: TElement | null }) | undefined;
}

/**
 * Builds a Light-DOM attribute/prop map by invoking `mapOwn` for element-specific props and
 * forwarding standard React host props (`className`, `style`, `ref`) only when defined.
 */
export function mapNvElementAttrs<TProps extends NvReactHostPropsBase>(
  props: TProps,
  mapOwn: (props: TProps, attrs: Record<string, unknown>) => void,
): Record<string, unknown> {
  const attrs: Record<string, unknown> = {};
  mapOwn(props, attrs);
  if (props.className !== undefined) attrs['className'] = props.className;
  if (props.style !== undefined) attrs['style'] = props.style;
  if (props.ref !== undefined) attrs['ref'] = props.ref;
  return attrs;
}

/**
 * Creates a zero-dependency typed React wrapper for a Light-DOM Custom Element, registering
 * `tagName` once via `define` and preserving `displayName` on the returned component function.
 */
export function createNvCustomElementComponent<TProps extends NvReactHostPropsBase>(
  createElement: NvReactCreateElement,
  tagName: string,
  displayName: string,
  define: (tag: string) => unknown,
  mapOwn: (props: TProps, attrs: Record<string, unknown>) => void,
): (props: TProps) => NvReactElementLike {
  define(tagName);
  const Component = (props: TProps): NvReactElementLike =>
    createElement(tagName, mapNvElementAttrs(props, mapOwn), props.children);
  Object.defineProperty(Component, 'name', { value: displayName, configurable: true });
  return Component;
}

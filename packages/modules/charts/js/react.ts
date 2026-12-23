import {
  ChartTheme,
  type ChartPalette,
  type ChartSelection,
  type ChartSpec,
} from '../web/ts/charts_hybrid.generated.ts';
import {
  NV_CHART_TAG,
  defineNvChartElement,
  type NvChartClientLike,
  type NvChartElement,
  type NvChartSelectHandler,
} from './element.ts';

/** Props accepted by the zero-dependency React `NvChart` wrapper. */
export interface NvChartProps {
  readonly client: NvChartClientLike | null;
  readonly spec: ChartSpec | null;
  readonly palette?: ChartPalette | null;
  readonly theme?: ChartTheme;
  readonly title?: string;
  readonly ariaLabel?: string;
  readonly width?: number | null;
  readonly height?: number | null;
  readonly interactive?: boolean;
  readonly selected?: ChartSelection | null;
  readonly onSelect?: NvChartSelectHandler | null;
  readonly className?: string;
  readonly style?: Readonly<Record<string, string | number>>;
  readonly id?: string;
}

/** Minimal structural React-compatible runtime (`React.createElement` / Preact `h`). */
export interface ReactLikeRuntime<TElement = unknown> {
  createElement(
    type: string,
    props: Record<string, unknown> | null,
    ...children: unknown[]
  ): TElement;
}

/**
 * Imperatively synchronizes `props` onto a mounted `NvChartElement` instance.
 * Shared by `createNvChart()` and custom framework adapters.
 */
export function syncNvChartElement(el: NvChartElement, props: NvChartProps): void {
  el.client = props.client;
  el.palette = props.palette ?? null;
  el.theme = props.theme ?? ChartTheme.Dark;
  el.chartTitle = props.title ?? '';
  el.chartAriaLabel = props.ariaLabel ?? '';
  el.width = props.width ?? null;
  el.height = props.height ?? null;
  el.interactive = props.interactive !== undefined ? props.interactive : props.onSelect != null;
  el.selected = props.selected ?? null;
  el.onSelect = props.onSelect ?? null;
  el.spec = props.spec;
}

/**
 * Creates a zero-dependency typed React (or Preact) `NvChart` component backed by the Light-DOM
 * `<nv-chart>` Custom Element. Pass `React` (or `{ createElement }`) once at app startup:
 *
 * ```ts
 * import React from 'react';
 * import { createNvChart } from '@nativeview/charts/react';
 * export const NvChart = createNvChart(React);
 * ```
 */
export function createNvChart<TElement = unknown>(
  react: ReactLikeRuntime<TElement>,
  tagName: string = NV_CHART_TAG,
): (props: NvChartProps) => TElement {
  defineNvChartElement(tagName);
  return function NvChart(props: NvChartProps): TElement {
    const domProps: Record<string, unknown> = {
      ref: (el: NvChartElement | null) => {
        if (el) {
          syncNvChartElement(el, props);
        }
      },
    };
    if (props.className !== undefined) domProps.className = props.className;
    if (props.style !== undefined) domProps.style = props.style;
    if (props.id !== undefined) domProps.id = props.id;
    return react.createElement(tagName, domProps);
  };
}

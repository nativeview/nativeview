import { describe, expect, it } from 'bun:test';
import { type Context, isValidElement, type ReactElement, type ReactNode, useContext } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { openNitroLink, type NitroLinksModule } from '@nativeview/nitro-ui';
import {
  RootProviders,
  type RendererContextValue,
  type RootProvidersProps,
} from 'nitro-ui-renderer/testing';

/** Wraps children inside NitroUI 0.6.1 `RootProviders` without loading native Nitro globals. */
export function buildRootProvidersTree(
  props: Omit<RootProvidersProps, 'children'>,
  children: ReactNode,
): ReactElement<RootProvidersProps> {
  return (
    <RootProviders renderer={props.renderer} viewController={props.viewController}>
      {children}
    </RootProviders>
  );
}

describe('NitroUI 0.6.1 RootProviders & nitro-links integration', () => {
  it('renders RootProviders and delivers renderer + viewController contexts to descendants', () => {
    const fakeRenderer: RendererContextValue = {
      createPortal: () => {
        throw new Error('unused in context probe');
      },
      flushSync: (update) => update(),
    };
    const fakeVc = { id: 'vc-test' } as unknown as NonNullable<RootProvidersProps['viewController']>;

    // Extract the exact React Context objects owned by `RootProviders` without importing native hybrids.
    const outer = RootProviders({ renderer: fakeRenderer, viewController: fakeVc, children: null });
    expect(isValidElement(outer)).toBe(true);
    const outerEl = outer as ReactElement<{ children?: ReactNode }>;
    const inner = outerEl.props.children;
    expect(isValidElement(inner)).toBe(true);
    const rendererCtx = outerEl.type as unknown as Context<RendererContextValue | undefined>;
    const rootCtx = (inner as ReactElement).type as unknown as Context<
      RootProvidersProps['viewController'] | undefined
    >;

    let observedRenderer: RendererContextValue | undefined;
    let observedVc: RootProvidersProps['viewController'] | undefined;
    function ContextProbe() {
      observedRenderer = useContext(rendererCtx);
      observedVc = useContext(rootCtx);
      return <span>{observedRenderer === fakeRenderer && observedVc === fakeVc ? 'bound' : 'missing'}</span>;
    }

    // Outside RootProviders, both contexts are undefined.
    const outsideHtml = renderToStaticMarkup(<ContextProbe />);
    expect(outsideHtml).toBe('<span>missing</span>');
    expect(observedRenderer).toBeUndefined();
    expect(observedVc).toBeUndefined();

    // Inside RootProviders, descendants receive both provided context values.
    const insideHtml = renderToStaticMarkup(
      buildRootProvidersTree({ renderer: fakeRenderer, viewController: fakeVc }, <ContextProbe />),
    );
    expect(insideHtml).toBe('<span>bound</span>');
    expect(observedRenderer).toBe(fakeRenderer);
    expect(observedVc).toBe(fakeVc);
  });

  it('handles valid, invalid, and rejected nitro-links openURL calls cleanly', async () => {
    const opened: string[] = [];
    const okLinks: NitroLinksModule = {
      openURL: async (url) => {
        opened.push(url);
      },
    };
    expect(await openNitroLink(okLinks, 'https://nativeview.org/#rust')).toBe(true);
    expect(await openNitroLink(okLinks, 'not-a-url')).toBe(false);
    expect(opened).toEqual(['https://nativeview.org/#rust']);

    const failingLinks: NitroLinksModule = {
      openURL: async () => {
        throw new Error('no application can open URL');
      },
    };
    expect(await openNitroLink(failingLinks, 'nv-unhandled://open')).toBe(false);
  });
});

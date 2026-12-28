import { useState } from 'react';
import { EmbedCard, ThemeTone } from '@nativeview/embed-card';
import { openNitroLink } from '@nativeview/nitro-ui';
import { Linking } from 'nitro-links';

const TAGS = ['rust', 'nitro-ui', 'binary-ffi', 'bare'];

export function App() {
  const [count, setCount] = useState(1);
  const [tone] = useState<ThemeTone>(ThemeTone.Ocean);
  return (
    <EmbedCard
      title="Nitro UI Embed Card" count={count} tone={tone} tags={TAGS}
      badge={{ label: 'NITRO 0.6', highlighted: true }}
      onIncrement={(payload) => setCount(payload.newCount)}
      onTagSelect={(payload) => { void openNitroLink(Linking, `https://nativeview.org/#${encodeURIComponent(payload.tag)}`); }}
    />
  );
}

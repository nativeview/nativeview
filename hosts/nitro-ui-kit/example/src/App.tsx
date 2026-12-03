import { useState } from 'react';
import { EmbedCard, ThemeTone } from '@nativeview/embed-card';

const TAGS = ['rust', 'nitro-ui', 'binary-ffi', 'bare'];

export function App() {
  const [count, setCount] = useState(1);
  const [tone] = useState<ThemeTone>(ThemeTone.Ocean);

  return (
    <EmbedCard
      title="Nitro UI Embed Card"
      count={count}
      tone={tone}
      tags={TAGS}
      badge={{ label: 'NITRO', highlighted: true }}
      onIncrement={(payload) => setCount(payload.newCount)}
      onTagSelect={() => {}}
    />
  );
}

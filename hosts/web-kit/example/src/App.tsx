import { useRef, useState } from 'react';
import { EmbedCard, ThemeTone, type EmbedCardHandle } from '@nativeview/embed-card';

const TONES = [
  { label: 'Ocean', value: ThemeTone.Ocean },
  { label: 'Sunset', value: ThemeTone.Sunset },
  { label: 'Forest', value: ThemeTone.Forest },
] as const;

const TAGS = ['rust', 'wasm', 'light-dom', 'binary-ffi'];

export function App() {
  const cardRef = useRef<EmbedCardHandle | null>(null);
  const [count, setCount] = useState(3);
  const [tone, setTone] = useState<ThemeTone>(ThemeTone.Ocean);
  const [showBadge, setShowBadge] = useState(true);
  const [multiSurface, setMultiSurface] = useState(false);
  const [events, setEvents] = useState<string[]>([]);

  const pushLog = (line: string) => {
    setEvents((prev) => [line, ...prev].slice(0, 8));
  };

  return (
    <main style={{ fontFamily: 'system-ui, sans-serif', maxWidth: 840, margin: '32px auto', padding: '0 16px' }}>
      <h1>NV Web Kit Example</h1>
      <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8, marginBottom: 16 }}>
        {TONES.map((item) => (
          <button key={item.label} type="button" onClick={() => setTone(item.value)}>
            Tone: {item.label}
          </button>
        ))}
        <button type="button" onClick={() => setCount((c) => c + 1)}>
          Host +1 ({count})
        </button>
        <button type="button" onClick={() => cardRef.current?.resetCount()}>
          Imperative Reset
        </button>
        <button type="button" onClick={() => setShowBadge((b) => !b)}>
          Badge: {showBadge ? 'On' : 'Off'}
        </button>
        <button type="button" onClick={() => setMultiSurface((m) => !m)}>
          Multi-Surface: {multiSurface ? '2' : '1'}
        </button>
      </div>

      <div style={{ display: 'grid', gridTemplateColumns: multiSurface ? '1fr 1fr' : '1fr', gap: 16 }}>
        <EmbedCard
          ref={cardRef}
          title="Primary Embed Card"
          count={count}
          tone={tone}
          tags={TAGS}
          badge={showBadge ? { label: 'LIVE', highlighted: true } : null}
          style={{ minHeight: 240 }}
          onIncrement={(detail) => {
            setCount(detail.newCount);
            pushLog(`onIncrement(newCount=${detail.newCount}, source=${detail.source})`);
          }}
          onTagSelect={(detail) => {
            pushLog(`onTagSelect(index=${detail.index}, tag=${detail.tag})`);
          }}
        />
        {multiSurface ? (
          <EmbedCard
            title="Secondary Surface"
            count={count * 2}
            tone={ThemeTone.Forest}
            tags={['shared', '@nativeview/web']}
            badge={{ label: 'SURFACE 2', highlighted: false }}
            style={{ minHeight: 240 }}
            onIncrement={(detail) => pushLog(`surface2 onIncrement(${detail.newCount})`)}
            onTagSelect={(detail) => pushLog(`surface2 onTagSelect(${detail.tag})`)}
          />
        ) : null}
      </div>

      <section style={{ marginTop: 20 }}>
        <h2>Outbound Event Log</h2>
        <ul>
          {events.length === 0 ? <li>Interact with the embedded card above.</li> : null}
          {events.map((line, i) => (
            <li key={`${i}-${line}`}>
              <code>{line}</code>
            </li>
          ))}
        </ul>
      </section>
    </main>
  );
}

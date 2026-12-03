import React, { useRef, useState } from 'react';
import { Button, SafeAreaView, ScrollView, StyleSheet, Text, View } from 'react-native';
import { Commands, EmbedCard, ThemeTone, type ComponentType } from '@nativeview/embed-card';

const TAGS = ['rust', 'fabric', 'binary-ffi', 'zero-compose'];

export default function App() {
  const cardRef = useRef<React.ComponentRef<ComponentType> | null>(null);
  const [count, setCount] = useState(2);
  const [tone, setTone] = useState<number>(ThemeTone.Ocean);
  const [showBadge, setShowBadge] = useState(true);
  const [lastEvent, setLastEvent] = useState('Interact with EmbedCard below.');

  return (
    <SafeAreaView style={styles.root}>
      <ScrollView contentContainerStyle={styles.content}>
        <Text style={styles.heading}>NVE React Native Fabric Example</Text>
        <View style={styles.row}>
          <Button title="Ocean" onPress={() => setTone(ThemeTone.Ocean)} />
          <Button title="Sunset" onPress={() => setTone(ThemeTone.Sunset)} />
          <Button title="Forest" onPress={() => setTone(ThemeTone.Forest)} />
          <Button title="Reset" onPress={() => cardRef.current && Commands.resetCount(cardRef.current)} />
          <Button title={showBadge ? 'Hide Badge' : 'Show Badge'} onPress={() => setShowBadge((v) => !v)} />
        </View>
        <EmbedCard
          ref={cardRef}
          style={styles.card}
          title="Embedded NVE Card"
          count={count}
          tone={tone}
          tags={TAGS}
          badge={showBadge ? { label: 'FABRIC', highlighted: true } : undefined}
          onIncrement={(ev) => {
            setCount(ev.nativeEvent.newCount);
            setLastEvent(`onIncrement(${ev.nativeEvent.newCount}, ${ev.nativeEvent.source})`);
          }}
          onTagSelect={(ev) => {
            setLastEvent(`onTagSelect(#${ev.nativeEvent.index}: ${ev.nativeEvent.tag})`);
          }}
        />
        <Text style={styles.log}>{lastEvent}</Text>
      </ScrollView>
    </SafeAreaView>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: '#f8fafc' },
  content: { padding: 16, gap: 12 },
  heading: { fontSize: 20, fontWeight: '700', color: '#0f172a' },
  row: { flexDirection: 'row', flexWrap: 'wrap', gap: 8 },
  card: { width: '100%', minHeight: 240 },
  log: { fontSize: 13, color: '#334155' },
});

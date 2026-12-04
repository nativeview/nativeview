package io.github.nativeview.android;

import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;

import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/** Shared in-memory {@link FrameHost} resource stub for Android component module unit tests. */
public final class TestResourceHost implements FrameHost {
    public final Map<Integer, ByteBuffer> bytes = new HashMap<>();
    public final Map<Integer, Key64> kinds = new HashMap<>();
    public final List<Integer> calls = new ArrayList<>();
    private Key64 kind = Key64.ZERO;

    public TestResourceHost put(int id, Key64 resourceKind, ByteBuffer data) {
        bytes.put(id, data);
        kinds.put(id, resourceKind);
        return this;
    }

    @Override public int send(FrameHost.EventWriter writer) { return 0; }
    @Override public boolean dispatchesSynchronously() { return false; }
    @Override public int scrollBy(int nodeId, float dx, float dy) { return 0; }
    @Override public long pressHit(float x, float y) { return 0L; }

    @Override
    public ByteBuffer resource(int id) {
        calls.add(id);
        kind = kinds.getOrDefault(id, Key64.ZERO);
        final ByteBuffer b = bytes.get(id);
        return b == null ? null : b.duplicate();
    }

    @Override
    public Key64 resourceKind() {
        return kind;
    }
}

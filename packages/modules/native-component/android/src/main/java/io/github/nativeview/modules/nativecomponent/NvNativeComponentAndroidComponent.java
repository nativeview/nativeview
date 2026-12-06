package io.github.nativeview.modules.nativecomponent;

import android.content.Context;
import android.view.View;
import android.view.ViewGroup;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.modules.nativecomponent.generated.NvNativeComponentTables.NativeComponent;

import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.Map;

/**
 * Android Views {@link NvAndroidNativeViewComponent} for {@code nv.native_component}: creates each
 * node's view through the {@link NvNativeComponentFactory} its component name resolves to in
 * {@link NvNativeComponentRegistry}, re-feeds it on props changes (row or in-place resource),
 * recreates it when the name changes (the name is the view subtag), and reports its events as
 * non-bubbling custom named events with payload. Unregistered (or oversized) names get the
 * placeholder view and one diagnostic per name.
 */
public final class NvNativeComponentAndroidComponent implements NvAndroidNativeViewComponent {
    private final NvNativeComponentRegistry factories;
    private final Map<Integer, Node> nodes = new HashMap<>();
    /**
     * Component name → view subtag ({@code ≥ 1}), so a name change remounts the node. Interned
     * rather than hashed (as the C++ hosts' 16-bit {@code xxh64}): Android subtags are full ints,
     * so a rename can never collide and keep a stale view.
     */
    private final Map<String, Integer> subtags = new HashMap<>();
    private int reconcileDepth;

    public NvNativeComponentAndroidComponent() {
        this(NvNativeComponentRegistry.shared());
    }

    public NvNativeComponentAndroidComponent(NvNativeComponentRegistry factories) {
        this.factories = factories != null ? factories : NvNativeComponentRegistry.shared();
    }

    @Override
    public Key64 tableKey() {
        return NativeComponent.KEY;
    }

    @Override
    public int subtag(SceneReader scene, TableReader table, int nodeIndex) {
        final int row = scene.rowOf(table, nodeIndex);
        final String name = row < 0 ? "" : scene.text(table, row, NativeComponent.COMPONENT);
        Integer tag = subtags.get(name);
        if (tag == null) {
            tag = subtags.size() + 1;
            subtags.put(name, tag);
        }
        return tag;
    }

    @Override
    public View mount(Context context, int nodeId, int subtag, SceneReader scene, TableReader table, FrameHost host, float density) {
        final Node n = new Node(nodeId, host);
        final int row = rowOf(scene, table, nodeId);
        n.name = row < 0 ? "" : scene.text(table, row, NativeComponent.COMPONENT);
        if (row >= 0) readProps(n, table, row, host);
        n.factory = factories.find(n.name);
        if (n.factory != null) {
            n.view = n.factory.create(context, n.props, (name, data) -> emit(n, name, data));
        } else {
            NvNativeComponentSupport.warnOnce(n.name);
            n.view = NvNativeComponentSupport.create(context, NvNativeComponentSupport.label(n.name), density);
        }
        final Node old = nodes.put(nodeId, n);
        if (old != null) release(old);
        return n.view;
    }

    @Override
    public void sync(View view, int nodeId, SceneReader scene, TableReader table, FrameHost host, float density, boolean full) {
        final Node n = nodes.get(nodeId);
        if (n == null || n.view != view) return;
        n.host = host;
        final int row = rowOf(scene, table, nodeId);
        if (row >= 0 && readProps(n, table, row, host) && n.factory != null) n.factory.update(n.view, n.props);
    }

    @Override
    public void onDirtyResource(int resourceId, SceneReader scene, TableReader table, FrameHost host, float density) {
        if (resourceId == 0 || nodes.isEmpty()) return;
        for (Node n : nodes.values()) {
            if (n.resourceId != resourceId) continue;
            n.host = host;
            final int row = rowOf(scene, table, n.nodeId);
            if (row >= 0 && readProps(n, table, row, host) && n.factory != null) n.factory.update(n.view, n.props);
        }
    }

    @Override
    public void unmount(View view, int nodeId) {
        final Node n = nodes.get(nodeId);
        if (n == null || n.view != view) return;
        nodes.remove(nodeId);
        release(n);
    }

    @Override
    public ViewGroup childContainer(View view) {
        for (Node n : nodes.values()) {
            if (n.view == view) return n.factory != null ? n.factory.childContainer(view) : null;
        }
        return null;
    }

    @Override
    public void onReconcileStart() {
        reconcileDepth++;
    }

    @Override
    public void onReconcileEnd() {
        if (reconcileDepth > 0) reconcileDepth--;
    }

    @Override
    public void clear() {
        final ArrayList<Node> live = new ArrayList<>(nodes.values());
        nodes.clear();
        for (Node n : live) release(n);
    }

    /** Number of live views (tests, diagnostics). */
    public int liveViews() {
        return nodes.size();
    }

    private static int rowOf(SceneReader scene, TableReader table, int nodeId) {
        final int index = scene.resolve(nodeId);
        return index <= 0 ? -1 : scene.rowOf(table, index);
    }

    /** Re-reads the node's props resource; {@code true} when the bytes changed. */
    private static boolean readProps(Node n, TableReader table, int row, FrameHost host) {
        final int id = table.u32(row, NativeComponent.PROPS);
        final ByteBuffer bytes = id == 0 ? null : host.resource(id);
        final byte[] props = NvNativeComponentSupport.props(bytes == null ? null : host.resourceKind(), bytes);
        n.resourceId = id;
        if (Arrays.equals(props, n.props)) return false;
        n.props = props;
        return true;
    }

    private boolean emit(Node n, String name, byte[] data) {
        if (!n.live || reconcileDepth != 0 || name == null || name.isEmpty()) return false;
        final long now = System.nanoTime() / 1000L;
        final int nodeId = n.nodeId;
        return n.host.send(r -> r.custom(nodeId, now, name, data, NvAbi.EVENT_FLAG_NO_BUBBLE)) == NvRuntimeAbi.STATUS_OK;
    }

    private static void release(Node n) {
        n.live = false;
        if (n.factory != null) n.factory.release(n.view);
    }

    private static final class Node {
        final int nodeId;
        FrameHost host;
        String name = "";
        byte[] props = new byte[0];
        int resourceId;
        NvNativeComponentFactory factory;
        View view;
        boolean live = true;

        Node(int nodeId, FrameHost host) {
            this.nodeId = nodeId;
            this.host = host;
        }
    }
}

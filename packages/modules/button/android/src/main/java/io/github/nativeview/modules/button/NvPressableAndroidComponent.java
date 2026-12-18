package io.github.nativeview.modules.button;

import android.content.Context;
import android.os.Build;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.android.NvControlViews;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.button.generated.NvButtonTables;

import java.util.HashMap;
import java.util.Map;

/**
 * Pluggable Android Views {@link NvAndroidNativeViewComponent} for {@code nv.pressable}: mounts an
 * unstyled child-hosting {@link FrameLayout} that enforces {@code Pressable.disabled || loading ||
 * coreDisabled}, exposes loading {@code stateDescription}, tracks focus, and routes presses
 * through {@code NvSceneRenderer.bindPress}.
 */
public final class NvPressableAndroidComponent implements NvAndroidNativeViewComponent {
    private final Map<Integer, NodeState> states = new HashMap<>();
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    private int reconcileDepth;

    @Override
    public Key64 tableKey() {
        return NvButtonTables.Pressable.KEY;
    }

    @Override
    public ViewGroup childContainer(View view) {
        return view instanceof FrameLayout ? (FrameLayout) view : null;
    }

    @Override
    public boolean handlesPress() {
        return true;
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
    public View mount(
            Context context,
            int nodeId,
            int subtag,
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density) {
        final FrameLayout frame = new FrameLayout(context);
        final NodeState st = new NodeState(frame, host);
        states.put(nodeId, st);
        frame.setOnFocusChangeListener((v, hasFocus) -> {
            if (reconcileDepth != 0 || st.host == null) return;
            if (hasFocus && v.isEnabled() && !st.effectiveDisabled) {
                st.host.send(r -> r.focus(nodeId, System.nanoTime() / 1000L));
            } else if (!hasFocus) {
                st.host.send(r -> r.blur(nodeId, System.nanoTime() / 1000L));
            }
        });
        applyRow(st, nodeId, scene, table, host);
        return frame;
    }

    @Override
    public void sync(
            View view,
            int nodeId,
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density,
            boolean full) {
        final NodeState st = states.get(nodeId);
        if (st == null || st.frame != view) return;
        applyRow(st, nodeId, scene, table, host);
    }

    @Override
    public void unmount(View view, int nodeId) {
        final NodeState st = states.remove(nodeId);
        final View target = st != null ? st.frame : view;
        if (target != null) {
            target.setOnClickListener(null);
            target.setOnFocusChangeListener(null);
        }
    }

    @Override
    public void clear() {
        for (NodeState st : states.values()) {
            st.frame.setOnClickListener(null);
            st.frame.setOnFocusChangeListener(null);
        }
        states.clear();
    }

    private void applyRow(NodeState st, int nodeId, SceneReader scene, TableReader table, FrameHost host) {
        st.host = host;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return;
        tables.bind(scene);
        final boolean disabled = table.bool(row, NvButtonTables.Pressable.DISABLED);
        final boolean loading = table.bool(row, NvButtonTables.Pressable.LOADING);
        final boolean blocked = disabled || loading || SceneSemantics.disabled(scene, tables, nodeIndex);
        st.effectiveDisabled = blocked;
        final boolean enabled = !blocked;
        final FrameLayout frame = st.frame;
        if (frame.isEnabled() != enabled) frame.setEnabled(enabled);
        if (frame.isClickable() != enabled) frame.setClickable(enabled);
        NvControlViews.applyFocusable(frame, enabled && scene.facts().focusableAt(nodeIndex) != 0);
        if (Build.VERSION.SDK_INT >= 30 && loading != st.lastLoading) {
            frame.setStateDescription(loading ? "Loading" : null);
            st.lastLoading = loading;
        }
    }

    private static final class NodeState {
        final FrameLayout frame;
        FrameHost host;
        boolean effectiveDisabled;
        boolean lastLoading;

        NodeState(FrameLayout frame, FrameHost host) {
            this.frame = frame;
            this.host = host;
        }
    }
}

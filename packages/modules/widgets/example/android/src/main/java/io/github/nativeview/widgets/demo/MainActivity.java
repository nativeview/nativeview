package io.github.nativeview.widgets.demo;

import android.app.Activity;
import android.appwidget.AppWidgetManager;
import android.content.ComponentName;
import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.RemoteViews;
import android.widget.ScrollView;
import android.widget.TextView;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.generated.NvJniFrame;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.modules.widgets.NvWidgetsHost;
import io.github.nativeview.modules.widgets.NvWidgetsNativeBridge;
import io.github.nativeview.modules.widgets.WidgetRemoteViewsLowerer;
import io.github.nativeview.modules.widgets.WidgetTypes;
import io.github.nativeview.modules.widgets.WidgetWireCodec;
import java.nio.ByteBuffer;

/**
 * Pure-framework (zero-AndroidX) host Activity rendering live inflated {@link RemoteViews}
 * previews for all 3 Rust Dioxus widgets and offering Home Screen pinning.
 */
public final class MainActivity extends Activity {
    private LinearLayout previewsContainer;
    private TextView statusText;
    private int renderCount;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        DemoWidgetsApplication.ensureNativeInitialized(this);

        final ScrollView scroll = new ScrollView(this);
        final LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        final int pad = dp(16);
        root.setPadding(pad, pad, pad, pad);

        final TextView title = new TextView(this);
        title.setText("NV Widgets Demo (Zero-AndroidX RemoteViews)");
        title.setTextSize(18f);
        root.addView(title);

        final LinearLayout controls = new LinearLayout(this);
        controls.setOrientation(LinearLayout.HORIZONTAL);
        final Button refreshBtn = new Button(this);
        refreshBtn.setText("Reload");
        refreshBtn.setOnClickListener(v -> {
            new NvWidgetsHost(this).reloadTimelines(0L, null);
            rebuildPreviews();
        });
        controls.addView(refreshBtn);

        final Button pinTodosBtn = new Button(this);
        pinTodosBtn.setText("Pin Tasks");
        pinTodosBtn.setOnClickListener(v -> requestPin(DemoWidgetProviders.TodosWidgetProvider.class));
        controls.addView(pinTodosBtn);

        final Button pinFocusBtn = new Button(this);
        pinFocusBtn.setText("Pin Focus");
        pinFocusBtn.setOnClickListener(v -> requestPin(DemoWidgetProviders.FocusWidgetProvider.class));
        controls.addView(pinFocusBtn);
        root.addView(controls);

        statusText = new TextView(this);
        statusText.setPadding(0, dp(6), 0, dp(10));
        root.addView(statusText);

        previewsContainer = new LinearLayout(this);
        previewsContainer.setOrientation(LinearLayout.VERTICAL);
        root.addView(previewsContainer);

        scroll.addView(root);
        setContentView(scroll);
        rebuildPreviews();
    }

    private void rebuildPreviews() {
        previewsContainer.removeAllViews();
        final WidgetRemoteViewsLowerer lowerer = new WidgetRemoteViewsLowerer();
        int ok = 0;
        if (addWidgetPreview(lowerer, "Tasks (Medium)", DemoWidgetProviders.KIND_TODOS, WidgetTypes.WidgetFamily.SYSTEM_MEDIUM, 320, 170)) ok++;
        if (addWidgetPreview(lowerer, "Deep Focus (Small)", DemoWidgetProviders.KIND_FOCUS, WidgetTypes.WidgetFamily.SYSTEM_SMALL, 180, 170)) ok++;
        if (addWidgetPreview(lowerer, "System Status (Medium)", DemoWidgetProviders.KIND_STATUS, WidgetTypes.WidgetFamily.SYSTEM_MEDIUM, 320, 170)) ok++;
        renderCount++;
        statusText.setText("Rendered " + ok + "/3 live Rust Dioxus RemoteViews scenes (rev " + renderCount + ")");
    }

    private boolean addWidgetPreview(
            WidgetRemoteViewsLowerer lowerer,
            String label,
            String kind,
            int family,
            int widthDp,
            int heightDp) {
        final TextView heading = new TextView(this);
        heading.setText(label);
        heading.setPadding(0, dp(10), 0, dp(4));
        previewsContainer.addView(heading);

        final FrameLayout host = new FrameLayout(this);
        final LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(dp(widthDp), dp(heightDp));
        host.setLayoutParams(lp);
        previewsContainer.addView(host);

        final NvWidgetsNativeBridge.Backend backend = NvWidgetsNativeBridge.backend();
        final int[] status = new int[1];
        final byte[] tlBytes = backend.getTimeline(kind, family, new byte[0], status);
        if (status[0] != NvRuntimeAbi.STATUS_OK || tlBytes == null) {
            return false;
        }
        final WidgetTypes.WidgetTimelineMeta meta = WidgetWireCodec.decodeTimelineMeta(tlBytes);
        if (meta.entries.isEmpty()) {
            return false;
        }
        final WidgetTypes.WidgetTimelineEntry entry = meta.entries.get(0);
        final long batch = backend.batchBegin(kind, family, new byte[0], status);
        if (status[0] != NvRuntimeAbi.STATUS_OK || batch == 0L) {
            return false;
        }
        final SceneReader reader = new SceneReader();
        try {
            final long[] header = new long[NvJniFrame.HEADER_LEN];
            final ByteBuffer[] slabs = new ByteBuffer[NvJniFrame.SLABS_LEN];
            final int renderStatus = backend.batchRender(batch, entry.effectiveEpochS, entry.stateBytes(), header, slabs);
            if (renderStatus != NvRuntimeAbi.STATUS_OK) {
                return false;
            }
            reader.attach(header, slabs);
            final long[] resKind = new long[1];
            final int[] resStatus = new int[1];
            final RemoteViews rv = lowerer.lower(
                    this,
                    reader,
                    /* appWidgetId= */ 1,
                    family,
                    entry.effectiveEpochS,
                    resourceId -> {
                        final byte[] payload = backend.batchResourcePayload(batch, resourceId, resKind, resStatus);
                        return resStatus[0] == NvRuntimeAbi.STATUS_OK ? payload : null;
                    });
            final View inflated = rv.apply(this, host);
            host.addView(inflated, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            return true;
        } finally {
            reader.detach();
            backend.batchEnd(batch);
        }
    }

    private void requestPin(Class<?> providerClass) {
        if (Build.VERSION.SDK_INT < 26) {
            return;
        }
        final AppWidgetManager mgr = AppWidgetManager.getInstance(this);
        if (mgr != null && mgr.isRequestPinAppWidgetSupported()) {
            mgr.requestPinAppWidget(new ComponentName(this, providerClass), null, null);
        }
    }

    private int dp(int value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }
}

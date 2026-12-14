package io.github.nativeview.widgets.demo;

import android.Manifest;
import android.app.Activity;
import android.appwidget.AppWidgetManager;
import android.content.ComponentName;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.widget.Button;
import android.widget.Chronometer;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.RemoteViews;
import android.widget.ScrollView;
import android.widget.TextView;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.generated.NvJniFrame;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.modules.widgets.LiveUpdateTypes;
import io.github.nativeview.modules.widgets.NvLiveUpdateActionReceiver;
import io.github.nativeview.modules.widgets.NvWidgetsHost;
import io.github.nativeview.modules.widgets.NvWidgetsNativeBridge;
import io.github.nativeview.modules.widgets.WidgetRemoteViewsLowerer;
import io.github.nativeview.modules.widgets.WidgetTypes;
import io.github.nativeview.modules.widgets.WidgetWireCodec;
import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.List;

/**
 * Pure-framework (zero-AndroidX) host Activity rendering live inflated {@link RemoteViews}
 * previews for all 3 Rust `view!` widgets, offering Home Screen pinning, and driving the
 * Android 16+ Live Update (Daytime / Moon) demo through {@link NvWidgetsHost}.
 */
public final class MainActivity extends Activity {
    private static final int REQ_POST_NOTIFICATIONS = 1001;
    private static final String CELESTIAL_INSTANCE_ID = "celestial-main";

    private NvWidgetsHost widgetsHost;
    private LinearLayout previewsContainer;
    private TextView liveUpdateStatusText;
    private TextView statusText;
    private int renderCount;
    private boolean resumedOnce;

    private String activeLiveActivityId;
    private boolean celestialMoonMode;
    private long celestialRev = 1L;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        super.onCreate(savedInstanceState);
        DemoWidgetsApplication.ensureNativeInitialized(this);
        widgetsHost = new NvWidgetsHost(this);

        final ScrollView scroll = new ScrollView(this);
        scroll.setClipToPadding(false);
        final LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        final int pad = dp(16);
        root.setPadding(pad, pad, pad, pad);
        scroll.setOnApplyWindowInsetsListener((v, insets) -> applySystemBarInsets(v, insets));

        final TextView title = new TextView(this);
        title.setText("NV Widgets Demo");
        title.setTextSize(20f);
        title.setTypeface(android.graphics.Typeface.DEFAULT_BOLD);
        root.addView(title);

        addLiveUpdateSection(root);

        final LinearLayout controls = new LinearLayout(this);
        controls.setOrientation(LinearLayout.HORIZONTAL);
        final Button refreshBtn = new Button(this);
        refreshBtn.setText("Reload");
        refreshBtn.setOnClickListener(v -> {
            widgetsHost.reloadTimelines(0L, null);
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
        configureSystemBarAppearance();
        NvLiveUpdateActionReceiver.setActionListener((actId, actionId, url) -> runOnUiThread(() -> {
            if ("toggle_mode".equals(actionId)) {
                toggleCelestialLiveUpdate();
                liveUpdateStatusText.setText(
                        "Action '" + actionId + "' handled -> " + modeLabel() + " (rev " + celestialRev + ")");
            }
        }));
        NvWidgetsHost.handleLaunchIntent(getIntent());
        rebuildPreviews();
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (resumedOnce) {
            rebuildPreviews();
        }
        resumedOnce = true;
    }

    @Override
    protected void onNewIntent(android.content.Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        NvWidgetsHost.handleLaunchIntent(intent);
    }

    @Override
    protected void onDestroy() {
        NvLiveUpdateActionReceiver.setActionListener(null);
        super.onDestroy();
    }

    private void addLiveUpdateSection(LinearLayout root) {
        final TextView heading = new TextView(this);
        heading.setText("Live Update (Daytime / Moon)");
        heading.setTextSize(15f);
        heading.setPadding(0, dp(12), 0, dp(4));
        root.addView(heading);

        final LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);

        final Button startBtn = new Button(this);
        startBtn.setText("Start Live");
        startBtn.setSingleLine(true);
        startBtn.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        startBtn.setOnClickListener(v -> startCelestialLiveUpdate());
        row.addView(startBtn);

        final Button toggleBtn = new Button(this);
        toggleBtn.setText("Day / Moon");
        toggleBtn.setSingleLine(true);
        toggleBtn.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        toggleBtn.setOnClickListener(v -> toggleCelestialLiveUpdate());
        row.addView(toggleBtn);

        final Button endBtn = new Button(this);
        endBtn.setText("End Live");
        endBtn.setSingleLine(true);
        endBtn.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        endBtn.setOnClickListener(v -> endCelestialLiveUpdate());
        row.addView(endBtn);

        root.addView(row);

        liveUpdateStatusText = new TextView(this);
        liveUpdateStatusText.setPadding(0, dp(4), 0, dp(10));
        final LiveUpdateTypes.LiveActivityCapabilities caps = widgetsHost.liveActivityCapabilities(0L);
        final int activeCount = widgetsHost.activeLiveActivities(0L).size();
        liveUpdateStatusText.setText(
                "Live Update idle (mode: Daytime | enabled=" + caps.enabled
                        + ", promoted=" + caps.promotedEnabled
                        + ", active=" + activeCount + ")");
        root.addView(liveUpdateStatusText);
    }

    private void startCelestialLiveUpdate() {
        if (!ensureNotificationPermission()) {
            liveUpdateStatusText.setText("Requested POST_NOTIFICATIONS permission; tap Start again.");
            return;
        }
        try {
            celestialRev++;
            final WidgetTypes.LiveActivitySummary summary = buildCelestialSummary(celestialMoonMode);
            final WidgetTypes.LiveActivityStartRequest req = new WidgetTypes.LiveActivityStartRequest(
                    DemoWidgetProviders.KIND_CELESTIAL,
                    CELESTIAL_INSTANCE_ID,
                    celestialRev,
                    fetchCelestialStateBytes(),
                    /* staleDateEpochS= */ null,
                    /* relevanceScore= */ 90.0,
                    summary);
            final byte[] wire = WidgetWireCodec.encodeLiveActivityStartRequest(req);
            activeLiveActivityId = widgetsHost.startLiveActivity(0L, wire);
            liveUpdateStatusText.setText(
                    "Live Update active (" + modeLabel() + ", rev " + celestialRev + ", id=" + activeLiveActivityId + ")");
        } catch (RuntimeException e) {
            liveUpdateStatusText.setText("Start Live Update failed: " + e.getMessage());
        }
    }

    private void toggleCelestialLiveUpdate() {
        celestialMoonMode = !celestialMoonMode;
        celestialRev++;
        if (activeLiveActivityId == null) {
            liveUpdateStatusText.setText("Mode set to " + modeLabel() + " (tap Start Live Update to post)");
            return;
        }
        try {
            final WidgetTypes.LiveActivitySummary summary = buildCelestialSummary(celestialMoonMode);
            final WidgetTypes.LiveActivityUpdateRequest req = new WidgetTypes.LiveActivityUpdateRequest(
                    activeLiveActivityId,
                    celestialRev,
                    fetchCelestialStateBytes(),
                    /* staleDateEpochS= */ null,
                    /* relevanceScore= */ 90.0,
                    summary);
            final byte[] wire = WidgetWireCodec.encodeLiveActivityUpdateRequest(req);
            widgetsHost.updateLiveActivity(0L, wire);
            liveUpdateStatusText.setText(
                    "Live Update updated (" + modeLabel() + ", rev " + celestialRev + ")");
        } catch (RuntimeException e) {
            liveUpdateStatusText.setText("Update Live Update failed: " + e.getMessage());
        }
    }

    private void endCelestialLiveUpdate() {
        if (activeLiveActivityId == null) {
            liveUpdateStatusText.setText("No active Live Update to end.");
            return;
        }
        try {
            celestialRev++;
            final WidgetTypes.LiveActivitySummary summary = buildCelestialSummary(celestialMoonMode);
            final WidgetTypes.LiveActivityEndRequest req = new WidgetTypes.LiveActivityEndRequest(
                    activeLiveActivityId,
                    celestialRev,
                    fetchCelestialStateBytes(),
                    WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE,
                    /* dismissAfterEpochS= */ null,
                    summary);
            final byte[] wire = WidgetWireCodec.encodeLiveActivityEndRequest(req);
            widgetsHost.endLiveActivity(0L, wire);
            final String endedId = activeLiveActivityId;
            activeLiveActivityId = null;
            liveUpdateStatusText.setText("Ended Live Update (" + endedId + ")");
        } catch (RuntimeException e) {
            liveUpdateStatusText.setText("End Live Update failed: " + e.getMessage());
        }
    }

    private static WidgetTypes.LiveActivitySummary buildCelestialSummary(boolean moonMode) {
        final long countdownTargetMs = System.currentTimeMillis() + (moonMode ? 9L * 60_000L : 26L * 60_000L);
        final LiveUpdateTypes.LiveActivityTimer timer =
                new LiveUpdateTypes.LiveActivityTimer(countdownTargetMs, true);
        if (!moonMode) {
            final List<WidgetTypes.LiveActivitySegment> segments = Arrays.asList(
                    new WidgetTypes.LiveActivitySegment(82, 0x3B82F6FF),
                    new WidgetTypes.LiveActivitySegment(18, 0xF59E0BFF));
            final List<LiveUpdateTypes.LiveActivityPoint> points = Arrays.asList(
                    new LiveUpdateTypes.LiveActivityPoint(0.5f, 0xFBBF24FF),
                    new LiveUpdateTypes.LiveActivityPoint(0.85f, 0xF97316FF));
            final List<LiveUpdateTypes.LiveActivityAction> actions = Arrays.asList(
                    new LiveUpdateTypes.LiveActivityAction("toggle_mode", "Switch to Moon", null, false));
            return new WidgetTypes.LiveActivitySummary(
                    "Daytime — 82% done",
                    "Sunset at 6:44 PM",
                    "2h 26m",
                    0.82f,
                    0xF59E0BFF,
                    segments,
                    points,
                    Boolean.TRUE,
                    null,
                    null,
                    null,
                    timer,
                    "nvwidgets://celestial/daytime",
                    actions);
        }
        final List<WidgetTypes.LiveActivitySegment> segments = Arrays.asList(
                new WidgetTypes.LiveActivitySegment(80, 0x6366F1FF),
                new WidgetTypes.LiveActivitySegment(20, 0xCBD5E1FF));
        final List<LiveUpdateTypes.LiveActivityPoint> points = Arrays.asList(
                new LiveUpdateTypes.LiveActivityPoint(0.5f, 0xA5B4FCFF));
        final List<LiveUpdateTypes.LiveActivityAction> actions = Arrays.asList(
                new LiveUpdateTypes.LiveActivityAction("toggle_mode", "Switch to Daytime", null, false));
        return new WidgetTypes.LiveActivitySummary(
                "Almost full — 80.4% lit",
                "Full moon in 4 days",
                "9h 7m",
                0.804f,
                0xC7D2FEFF,
                segments,
                points,
                Boolean.TRUE,
                null,
                null,
                null,
                timer,
                "nvwidgets://celestial/moon",
                actions);
    }

    private byte[] fetchCelestialStateBytes() {
        final NvWidgetsNativeBridge.Backend backend = NvWidgetsNativeBridge.backend();
        final int[] status = new int[1];
        final byte[] tlBytes = backend.getTimeline(
                DemoWidgetProviders.KIND_CELESTIAL,
                WidgetTypes.WidgetFamily.LIVE_ACTIVITY_LOCK_SCREEN,
                new byte[0],
                status);
        if (status[0] == NvRuntimeAbi.STATUS_OK && tlBytes != null) {
            final WidgetTypes.WidgetTimelineMeta meta = WidgetWireCodec.decodeTimelineMeta(tlBytes);
            if (!meta.entries.isEmpty()) {
                return meta.entries.get(0).stateBytes();
            }
        }
        return new byte[0];
    }

    private boolean ensureNotificationPermission() {
        if (Build.VERSION.SDK_INT < 33) {
            return true;
        }
        if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) {
            return true;
        }
        requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, REQ_POST_NOTIFICATIONS);
        return false;
    }

    private String modeLabel() {
        return celestialMoonMode ? "Moon" : "Daytime";
    }

    private void rebuildPreviews() {
        previewsContainer.removeAllViews();
        final WidgetRemoteViewsLowerer lowerer = new WidgetRemoteViewsLowerer();
        int ok = 0;
        if (addWidgetPreview(lowerer, "Tasks (Medium)", DemoWidgetProviders.KIND_TODOS, WidgetTypes.WidgetFamily.SYSTEM_MEDIUM, 320, 170)) ok++;
        if (addWidgetPreview(lowerer, "Deep Focus (Small)", DemoWidgetProviders.KIND_FOCUS, WidgetTypes.WidgetFamily.SYSTEM_SMALL, 180, 170)) ok++;
        if (addWidgetPreview(lowerer, "System Status (Medium)", DemoWidgetProviders.KIND_STATUS, WidgetTypes.WidgetFamily.SYSTEM_MEDIUM, 320, 170)) ok++;
        renderCount++;
        statusText.setText("Rendered " + ok + "/3 live Rust RemoteViews scenes (rev " + renderCount + ")");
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
            clampCountdownChronometers(inflated);
            host.addView(inflated, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            return true;
        } finally {
            reader.detach();
            backend.batchEnd(batch);
        }
    }

    private static void clampCountdownChronometers(View view) {
        if (view instanceof Chronometer) {
            final Chronometer c = (Chronometer) view;
            if (Build.VERSION.SDK_INT >= 24 && c.isCountDown()) {
                c.setOnChronometerTickListener(ch -> {
                    if (SystemClock.elapsedRealtime() >= ch.getBase()) {
                        ch.stop();
                        ch.setText("0:00");
                    }
                });
            }
        } else if (view instanceof ViewGroup) {
            final ViewGroup vg = (ViewGroup) view;
            for (int i = 0; i < vg.getChildCount(); i++) {
                clampCountdownChronometers(vg.getChildAt(i));
            }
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

    private void configureSystemBarAppearance() {
        if (Build.VERSION.SDK_INT < 30 || getWindow() == null) return;
        final android.view.WindowInsetsController ctrl = getWindow().getInsetsController();
        if (ctrl == null) return;
        final int night = getResources().getConfiguration().uiMode
                & android.content.res.Configuration.UI_MODE_NIGHT_MASK;
        final int mask = android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                | android.view.WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
        ctrl.setSystemBarsAppearance(night == android.content.res.Configuration.UI_MODE_NIGHT_YES ? 0 : mask, mask);
    }

    @SuppressWarnings("deprecation")
    private static WindowInsets applySystemBarInsets(View view, WindowInsets insets) {
        if (Build.VERSION.SDK_INT >= 30) {
            final android.graphics.Insets bars = insets.getInsets(WindowInsets.Type.systemBars());
            view.setPadding(bars.left, bars.top, bars.right, bars.bottom);
        } else {
            view.setPadding(
                    insets.getSystemWindowInsetLeft(),
                    insets.getSystemWindowInsetTop(),
                    insets.getSystemWindowInsetRight(),
                    insets.getSystemWindowInsetBottom());
        }
        return insets;
    }

    private int dp(int value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }
}

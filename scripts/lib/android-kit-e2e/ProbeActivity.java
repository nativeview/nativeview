package io.github.nativeview.kite2e;

import android.app.Activity;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.TextView;

import io.github.nativeview.android.NvAndroidViewSurface;
import io.github.nativeview.host.BinReader;
import io.github.nativeview.host.BinTag;
import io.github.nativeview.host.BinWriter;
import io.github.nativeview.host.SurfaceMeasure;
import io.github.nativeview.host.generated.NvRuntimeAbi;

import java.io.File;
import java.util.ArrayList;
import java.util.List;

/**
 * Shared live Android Emulator E2E probe Activity for `hosts/nitro-ui-kit` and `hosts/rn-kit`.
 * Exercises real `libnv_android_shell.so` + `libembed_card.so` through `NvAndroidViewSurface`,
 * `BinWriter`/`BinReader`, intrinsic measurement, native View press dispatch, `reset_count`,
 * and deterministic teardown.
 */
public final class ProbeActivity extends Activity {
    private static final String TAG = "NvAndroidKitE2E";
    private final Handler main = new Handler(Looper.getMainLooper());
    private boolean started;

    private static final class IncrementEvent {
        final long newCount;
        final String source;

        IncrementEvent(long newCount, String source) {
            this.newCount = newCount;
            this.source = source;
        }
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        final FrameLayout root = new FrameLayout(this);
        root.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT));
        setContentView(root);

        if (!started) {
            started = true;
            final String kitLabel = getIntent().getStringExtra("kit_label") != null
                    ? getIntent().getStringExtra("kit_label") : "Kit";
            final String libName = getIntent().getStringExtra("lib_name") != null
                    ? getIntent().getStringExtra("lib_name") : "embed_card";
            main.postDelayed(() -> runProbe(root, kitLabel, libName), 150L);
        }
    }

    private void runProbe(FrameLayout root, String kitLabel, String libName) {
        NvAndroidViewSurface surface = null;
        try {
            final String nativeDir = getApplicationInfo().nativeLibraryDir;
            final File appSo = new File(nativeDir, "lib" + libName + ".so");
            if (!appSo.isFile()) {
                fail(kitLabel, "missing native app library: " + appSo.getAbsolutePath());
                return;
            }

            surface = new NvAndroidViewSurface(this);
            final float density = getResources().getDisplayMetrics().density;
            final int wPx = Math.round(390f * density);
            final int hPx = Math.round(320f * density);
            root.addView(surface, new FrameLayout.LayoutParams(wPx, hPx));
            surface.measure(
                    View.MeasureSpec.makeMeasureSpec(wPx, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(hPx, View.MeasureSpec.EXACTLY));
            surface.layout(0, 0, wPx, hPx);

            final List<IncrementEvent> events = new ArrayList<>();
            surface.setOnEmittedEvent((eventName, payloadBytes) -> {
                if ("on_increment".equals(eventName)) {
                    final IncrementEvent ev = decodeIncrementEvent(payloadBytes);
                    if (ev != null) events.add(ev);
                }
            });

            final int attachRc = surface.attachApp(appSo.getAbsolutePath(), false);
            if (attachRc != NvRuntimeAbi.STATUS_OK) {
                fail(kitLabel, "attachApp failed rc=" + attachRc + " err=" + surface.lastError());
                return;
            }
            surface.render();

            final int viewCount = countViews(surface);
            if (viewCount < 5) {
                fail(kitLabel, "expected >= 5 rendered Android Views, got " + viewCount);
                return;
            }

            final String expectedTitle = kitLabel + " Android E2E";
            final byte[] props = encodeEmbedCardProps(
                    expectedTitle, 4L, 1L, new String[]{"rust", "android"}, "LIVE", true);
            if (!surface.setPropsBytes(props)) {
                fail(kitLabel, "setPropsBytes returned false err=" + surface.lastError());
                return;
            }
            surface.render();

            final List<TextView> labelsAfterProps = collectTextViews(surface);
            if (findTextView(labelsAfterProps, expectedTitle) == null
                    || findTextView(labelsAfterProps, "Count: 4") == null
                    || findTextView(labelsAfterProps, "LIVE") == null
                    || findTextView(labelsAfterProps, "#rust") == null
                    || findTextView(labelsAfterProps, "#android") == null) {
                fail(kitLabel, "missing expected prop labels; got=" + labelTexts(labelsAfterProps));
                return;
            }

            final SurfaceMeasure measured = surface.measureSurface(
                    0f, 0f, 390f, Float.POSITIVE_INFINITY, NvRuntimeAbi.MEASURE_FLAG_DRY_RUN);
            if (measured == null || measured.width <= 0f || measured.height <= 0f) {
                fail(kitLabel, "measureSurface returned invalid size: w="
                        + (measured != null ? measured.width : -1f)
                        + " h=" + (measured != null ? measured.height : -1f));
                return;
            }
            // Also verify Android's Model A onMeasure(AT_MOST, UNSPECIFIED) resolves positive height.
            surface.measure(
                    View.MeasureSpec.makeMeasureSpec(wPx, View.MeasureSpec.AT_MOST),
                    View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED));
            if (surface.getMeasuredWidth() <= 0 || surface.getMeasuredHeight() <= 0) {
                fail(kitLabel, "onMeasure(AT_MOST, UNSPECIFIED) returned "
                        + surface.getMeasuredWidth() + "x" + surface.getMeasuredHeight());
                return;
            }
            surface.measure(
                    View.MeasureSpec.makeMeasureSpec(wPx, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(hPx, View.MeasureSpec.EXACTLY));
            surface.layout(0, 0, wPx, hPx);

            final TextView incLabel = findTextView(labelsAfterProps, "+1 Increment");
            final View incButton = incLabel != null && incLabel.getParent() instanceof View
                    ? (View) incLabel.getParent() : null;
            if (incButton == null || !incButton.isClickable()) {
                fail(kitLabel, "could not find clickable '+1 Increment' button view");
                return;
            }

            if (!incButton.performClick()) {
                fail(kitLabel, "incButton.performClick() returned false");
                return;
            }
            surface.render();

            final List<TextView> labelsAfterTap = collectTextViews(surface);
            if (findTextView(labelsAfterTap, "Count: 5") == null) {
                fail(kitLabel, "tap did not update count to 'Count: 5'; labels=" + labelTexts(labelsAfterTap));
                return;
            }
            if (events.isEmpty()) {
                fail(kitLabel, "missing on_increment event after button tap");
                return;
            }
            final IncrementEvent tapEv = events.get(events.size() - 1);
            if (tapEv.newCount != 5L || !"button".equals(tapEv.source)) {
                fail(kitLabel, "unexpected tap event: count=" + tapEv.newCount + " source=" + tapEv.source);
                return;
            }

            final int resetRc = surface.dispatchCustomEvent("reset_count", encodeEmptyMap());
            if (resetRc != NvRuntimeAbi.STATUS_OK) {
                fail(kitLabel, "dispatchCustomEvent(reset_count) failed rc=" + resetRc);
                return;
            }
            surface.render();

            final List<TextView> labelsAfterReset = collectTextViews(surface);
            if (findTextView(labelsAfterReset, "Count: 0") == null) {
                fail(kitLabel, "reset_count did not update count to 'Count: 0'; labels=" + labelTexts(labelsAfterReset));
                return;
            }
            final IncrementEvent resetEv = events.get(events.size() - 1);
            if (resetEv.newCount != 0L || !"reset".equals(resetEv.source)) {
                fail(kitLabel, "unexpected reset event: count=" + resetEv.newCount + " source=" + resetEv.source);
                return;
            }

            surface.setOnEmittedEvent(null);
            surface.destroy();
            root.removeView(surface);
            surface = null;

            final String resultJson = "{"
                    + "\"status\":\"PASS\","
                    + "\"kit\":\"" + escapeJson(kitLabel) + "\","
                    + "\"view_count\":" + viewCount + ","
                    + "\"measured_width\":" + measured.width + ","
                    + "\"measured_height\":" + measured.height + ","
                    + "\"increment_events\":" + events.size() + ","
                    + "\"post_tap_count\":\"Count: 5\","
                    + "\"post_reset_count\":\"Count: 0\""
                    + "}";
            Log.i(TAG, "NV_ANDROID_KIT_E2E_RESULT: " + resultJson);
            finish();
        } catch (Throwable t) {
            if (surface != null) {
                try { surface.destroy(); } catch (Throwable ignored) {}
            }
            fail(kitLabel, "uncaught exception: " + t.getClass().getName() + ": " + t.getMessage());
        }
    }

    private void fail(String kitLabel, String detail) {
        final String resultJson = "{"
                + "\"status\":\"FAIL\","
                + "\"kit\":\"" + escapeJson(kitLabel) + "\","
                + "\"detail\":\"" + escapeJson(detail) + "\""
                + "}";
        Log.e(TAG, "NV_ANDROID_KIT_E2E_RESULT: " + resultJson);
        finish();
    }

    private static byte[] encodeEmbedCardProps(
            String title, long count, long tone, String[] tags, String badgeLabel, boolean badgeHighlighted) {
        final BinWriter w = new BinWriter(128);
        final long rootMark = w.beginMap(5);
        w.writeMapKey("title");
        w.writeStr(title);
        w.writeMapKey("count");
        w.writeI64(count);
        w.writeMapKey("tone");
        w.writeI64(tone);
        w.writeMapKey("tags");
        final long tagsMark = w.beginArray(tags.length);
        for (String tag : tags) w.writeStr(tag);
        w.end(tagsMark);
        w.writeMapKey("badge");
        final long badgeMark = w.beginMap(2);
        w.writeMapKey("label");
        w.writeStr(badgeLabel);
        w.writeMapKey("highlighted");
        w.writeBool(badgeHighlighted);
        w.end(badgeMark);
        w.end(rootMark);
        return w.toByteArray();
    }

    private static byte[] encodeEmptyMap() {
        final BinWriter w = new BinWriter(16);
        final long m = w.beginMap(0);
        w.end(m);
        return w.toByteArray();
    }

    private static IncrementEvent decodeIncrementEvent(byte[] payload) {
        if (payload == null || payload.length == 0) return null;
        final BinReader r = new BinReader(payload);
        if (r.peekTag() != BinTag.MAP) return null;
        final BinReader.ReadMark map = r.beginMap();
        long newCount = -1L;
        String source = "";
        for (int i = 0; i < map.count; i++) {
            final String key = r.readMapKey();
            if ("new_count".equals(key)) {
                newCount = r.peekTag() == BinTag.I64 ? r.readI64() : (long) r.readF64();
            } else if ("source".equals(key)) {
                source = r.readStr();
            } else {
                r.skipValue();
            }
        }
        r.end(map);
        return new IncrementEvent(newCount, source);
    }

    private static int countViews(View v) {
        int total = 1;
        if (v instanceof ViewGroup) {
            final ViewGroup vg = (ViewGroup) v;
            for (int i = 0; i < vg.getChildCount(); i++) total += countViews(vg.getChildAt(i));
        }
        return total;
    }

    private static List<TextView> collectTextViews(View v) {
        final List<TextView> out = new ArrayList<>();
        collectTextViewsInto(v, out);
        return out;
    }

    private static void collectTextViewsInto(View v, List<TextView> out) {
        if (v instanceof TextView) out.add((TextView) v);
        if (v instanceof ViewGroup) {
            final ViewGroup vg = (ViewGroup) v;
            for (int i = 0; i < vg.getChildCount(); i++) collectTextViewsInto(vg.getChildAt(i), out);
        }
    }

    private static TextView findTextView(List<TextView> views, String exact) {
        for (TextView tv : views) {
            final CharSequence cs = tv.getText();
            if (cs != null && exact.contentEquals(cs)) return tv;
        }
        return null;
    }

    private static List<String> labelTexts(List<TextView> views) {
        final List<String> texts = new ArrayList<>(views.size());
        for (TextView tv : views) {
            texts.add(tv.getText() != null ? tv.getText().toString() : "");
        }
        return texts;
    }

    private static String escapeJson(String s) {
        if (s == null) return "";
        return s.replace("\\", "\\\\").replace("\"", "\\\"").replace("\n", "\\n").replace("\r", "\\r");
    }
}

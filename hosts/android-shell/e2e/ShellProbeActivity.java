package io.github.nativeview.shelle2e;

import android.app.Activity;
import android.content.Context;
import android.os.Bundle;
import android.os.SystemClock;
import android.util.Log;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvAndroidViewSurface;
import io.github.nativeview.host.BinReader;
import io.github.nativeview.host.BinTag;
import io.github.nativeview.host.BinWriter;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.modules.nativecomponent.NvNativeComponentAndroidComponent;
import io.github.nativeview.modules.nativecomponent.NvNativeComponentFactory;
import io.github.nativeview.modules.nativecomponent.NvNativeComponentRegistry;
import io.github.nativeview.modules.nativecomponent.NvNativeComponentSupport;

import java.io.File;

/**
 * Live Android Emulator instrumentation Activity for `hosts/android-shell` +
 * `packages/modules/native-component/android` running over real `libnv_android_shell.so` JNI.
 */
public final class ShellProbeActivity extends Activity {
    private static final String TAG = "NvAndroidShellE2E";
    private boolean started;
    private boolean destroyed;

    private static final class GaugeFactory implements NvNativeComponentFactory {
        int created;
        int updated;
        int released;
        long lastValue = -1L;
        View lastView;
        FrameLayout childSlot;
        Emitter lastEmitter;

        @Override
        public View create(Context context, byte[] props, Emitter emit) {
            created++;
            lastValue = decodeValue(props);
            lastEmitter = emit;
            final FrameLayout outer = new FrameLayout(context);
            final FrameLayout inner = new FrameLayout(context);
            outer.addView(inner);
            lastView = outer;
            childSlot = inner;
            return outer;
        }

        @Override
        public void update(View view, byte[] props) {
            if (view == lastView) updated++;
            lastValue = decodeValue(props);
        }

        @Override
        public void release(View view) {
            if (view == lastView) released++;
        }

        @Override
        public ViewGroup childContainer(View view) {
            return view == lastView ? childSlot : null;
        }
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        final FrameLayout root = new FrameLayout(this);
        root.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        setContentView(root);
        if (!started) {
            started = true;
            root.post(() -> {
                if (!destroyed) runProbe(root);
            });
        }
    }

    @Override
    protected void onDestroy() {
        destroyed = true;
        super.onDestroy();
    }

    private void runProbe(FrameLayout root) {
        NvAndroidViewSurface surface = null;
        try {
            final File appSo = new File(getApplicationInfo().nativeLibraryDir, "libnv_android_e2e_app.so");
            if (!appSo.isFile()) {
                fail("missing libnv_android_e2e_app.so at " + appSo.getAbsolutePath());
                return;
            }

            final NvNativeComponentRegistry ncRegistry = new NvNativeComponentRegistry();
            final GaugeFactory gauge = new GaugeFactory();
            ncRegistry.register("E2eGauge", gauge);
            final NvNativeComponentAndroidComponent ncComp = new NvNativeComponentAndroidComponent(ncRegistry);
            final NvAndroidComponentRegistry components = new NvAndroidComponentRegistry();
            components.register(ncComp);

            surface = new NvAndroidViewSurface(this, 1, components);
            final float density = getResources().getDisplayMetrics().density;
            final int wPx = Math.round(390f * density);
            final int hPx = Math.round(560f * density);
            root.addView(surface, new FrameLayout.LayoutParams(wPx, hPx));
            layoutExact(surface, wPx, hPx);

            final int attachRc = surface.attachApp(appSo.getAbsolutePath(), false);
            if (attachRc != NvRuntimeAbi.STATUS_OK) {
                fail("attachApp failed rc=" + attachRc + " err=" + surface.lastError());
                return;
            }
            final boolean rendered = surface.render();
            layoutExact(surface, wPx, hPx);

            // 1. Verify leaf text, mixed text-with-children (+ Typography), native component, and placeholder.
            final View titleView = surface.findViewWithTag("e2e-title");
            if (!(titleView instanceof TextView) || !"Android Shell E2E".contentEquals(((TextView) titleView).getText())) {
                fail("missing expected leaf title TextView; rendered=" + rendered
                        + " err=" + surface.lastError()
                        + " titleView=" + (titleView != null ? titleView.getClass().getSimpleName() : "null")
                        + " tree=" + dumpTree(surface));
                return;
            }
            final View mixedRaw = surface.findViewWithTag("e2e-mixed");
            if (!(mixedRaw instanceof ViewGroup)) {
                fail("mixed node did not realize as ViewGroup");
                return;
            }
            final ViewGroup mixed = (ViewGroup) mixedRaw;
            if (mixed.getChildCount() != 2 || !(mixed.getChildAt(0) instanceof TextView)) {
                fail("mixed node expected 2 children (owned TextView + child button), got " + mixed.getChildCount());
                return;
            }
            final TextView mixedText = (TextView) mixed.getChildAt(0);
            final int expectedColor = Rgba.toArgb(16 | (96 << 8) | (200 << 16) | (255 << 24));
            if (!"Mixed Header".contentEquals(mixedText.getText())
                    || !mixedText.getTypeface().isBold()
                    || mixedText.getCurrentTextColor() != expectedColor
                    || Math.abs(mixedText.getTextSize() - 18f * density) > 1.5f) {
                fail("mixed owned TextView text/style mismatch: '" + mixedText.getText()
                        + "' color=" + mixedText.getCurrentTextColor() + " sizePx=" + mixedText.getTextSize());
                return;
            }
            if (Math.abs(mixed.getWidth() - Math.round(360f * density)) > 2
                    || Math.abs(mixed.getHeight() - Math.round(90f * density)) > 2) {
                fail("mixed container laid-out bounds mismatch: " + mixed.getWidth() + "x" + mixed.getHeight());
                return;
            }
            final View mixedBtn = surface.findViewWithTag("e2e-mixed-btn");
            if (mixedBtn == null || mixedBtn.getParent() != mixed || !mixedBtn.isClickable()
                    || Math.abs(mixedBtn.getWidth() - Math.round(140f * density)) > 2
                    || Math.abs(mixedBtn.getHeight() - Math.round(44f * density)) > 2) {
                fail("mixed child button not mounted, not clickable, or wrong bounds");
                return;
            }

            if (gauge.created != 1 || gauge.lastValue != 42L || gauge.lastEmitter == null
                    || gauge.lastView == null || gauge.lastView.getWidth() <= 0 || gauge.lastView.getHeight() <= 0) {
                fail("E2eGauge factory initial create/bounds failed: created=" + gauge.created + " val=" + gauge.lastValue);
                return;
            }
            if (gauge.childSlot == null || gauge.childSlot.getChildCount() != 1) {
                fail("E2eGauge NV child not mounted in factory childContainer");
                return;
            }
            final View missingView = surface.findViewWithTag("e2e-missing");
            final String expectedPlaceholder = NvNativeComponentSupport.label("MissingWidget");
            if (!(missingView instanceof TextView)
                    || !expectedPlaceholder.contentEquals(((TextView) missingView).getText())
                    || missingView.getWidth() <= 0 || missingView.getHeight() <= 0) {
                fail("MissingWidget placeholder mismatch");
                return;
            }

            // 2. Real touch tap (ACTION_DOWN + ACTION_UP) at mixedBtn's center through surface.dispatchTouchEvent.
            if (!tapCenterInSurface(surface, mixedBtn)) {
                fail("surface.dispatchTouchEvent tap on mixedBtn was not handled");
                return;
            }
            surface.render();
            if (mixed.getChildAt(0) != mixedText || !"Mixed Updated: 1".contentEquals(mixedText.getText())) {
                fail("mixed owned TextView did not update in place: '" + mixedText.getText() + "'");
                return;
            }
            if (gauge.updated != 1 || gauge.lastValue != 99L) {
                fail("E2eGauge binary props update failed: updated=" + gauge.updated + " val=" + gauge.lastValue);
                return;
            }

            // 3. Emit custom event from Android native component factory back to native app over JNI.
            if (!gauge.lastEmitter.emit("onGaugeChange", encodeTickPayload(7L))) {
                fail("E2eGauge emitter.emit returned false");
                return;
            }
            surface.render();
            final TextView statusView = (TextView) surface.findViewWithTag("e2e-status");
            if (statusView == null || !"press=1 gauge=1 close=0".contentEquals(statusView.getText())) {
                fail("status after gauge custom event mismatch: " + (statusView != null ? statusView.getText() : "null"));
                return;
            }

            // 4. Open modal overlay + request scroll offset, then close via Back key dispatch.
            final int openRc = surface.dispatchCustomEvent("open_overlay", encodeEmptyMap());
            if (openRc != NvRuntimeAbi.STATUS_OK) {
                fail("dispatchCustomEvent(open_overlay) failed rc=" + openRc);
                return;
            }
            surface.render();
            layoutExact(surface, wPx, hPx);

            final View scrollRaw = surface.findViewWithTag("e2e-scroll");
            if (!(scrollRaw instanceof ScrollView)) {
                fail("scroll container did not realize as ScrollView");
                return;
            }
            final int expectedScrollY = Math.round(120f * density);
            if (Math.abs(scrollRaw.getScrollY() - expectedScrollY) > 2) {
                fail("scroll offset mismatch: got=" + scrollRaw.getScrollY() + " expected=" + expectedScrollY);
                return;
            }
            final View overlayView = surface.findViewWithTag("e2e-overlay");
            if (overlayView == null || overlayView.getVisibility() != View.VISIBLE) {
                fail("modal overlay did not become visible after open_overlay");
                return;
            }

            final boolean backConsumed = surface.dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK));
            surface.dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BACK));
            surface.render();
            if (!backConsumed || !"press=1 gauge=1 close=1".contentEquals(statusView.getText())) {
                fail("Back close-request failed: consumed=" + backConsumed + " status='" + statusView.getText() + "'");
                return;
            }
            if (overlayView.getVisibility() != View.GONE) {
                fail("overlay did not hide after Back close-request");
                return;
            }

            // 5. Unmount native component node -> verify release + clean JNI teardown.
            if (surface.dispatchCustomEvent("unmount_gauge", encodeEmptyMap()) != NvRuntimeAbi.STATUS_OK) {
                fail("dispatchCustomEvent(unmount_gauge) failed");
                return;
            }
            surface.render();
            if (gauge.released != 1 || ncComp.liveViews() != 1) {
                fail("E2eGauge unmount failed: released=" + gauge.released + " live=" + ncComp.liveViews());
                return;
            }

            final int scrollY = scrollRaw.getScrollY();
            surface.destroy();
            root.removeView(surface);
            surface = null;
            if (ncComp.liveViews() != 0) {
                fail("native component liveViews != 0 after surface.destroy()");
                return;
            }

            final String resultJson = "{"
                    + "\"status\":\"PASS\","
                    + "\"mixed_text\":\"Mixed Updated: 1\","
                    + "\"gauge_created\":" + gauge.created + ","
                    + "\"gauge_updated\":" + gauge.updated + ","
                    + "\"gauge_released\":" + gauge.released + ","
                    + "\"scroll_y\":" + scrollY + ","
                    + "\"final_status\":\"press=1 gauge=1 close=1\""
                    + "}";
            Log.i(TAG, "NV_ANDROID_SHELL_E2E_RESULT: " + resultJson);
            finish();
        } catch (Throwable t) {
            fail("uncaught " + t.getClass().getName() + ": " + t.getMessage());
        } finally {
            if (surface != null) {
                try { surface.destroy(); } catch (Throwable ignored) {}
                try { root.removeView(surface); } catch (Throwable ignored) {}
            }
        }
    }

    private static boolean tapCenterInSurface(ViewGroup surface, View target) {
        float x = target.getWidth() * 0.5f;
        float y = target.getHeight() * 0.5f;
        for (View cur = target; cur != null && cur != surface; ) {
            x += cur.getLeft() - cur.getScrollX();
            y += cur.getTop() - cur.getScrollY();
            cur = cur.getParent() instanceof View ? (View) cur.getParent() : null;
        }
        final long downTime = SystemClock.uptimeMillis();
        final MotionEvent down = MotionEvent.obtain(downTime, downTime, MotionEvent.ACTION_DOWN, x, y, 0);
        final MotionEvent up = MotionEvent.obtain(downTime, downTime + 20L, MotionEvent.ACTION_UP, x, y, 0);
        try {
            final boolean d = surface.dispatchTouchEvent(down);
            final boolean u = surface.dispatchTouchEvent(up);
            return d && u;
        } finally {
            down.recycle();
            up.recycle();
        }
    }

    private void fail(String detail) {
        final String escaped = detail == null ? "" : detail.replace("\\", "\\\\").replace("\"", "\\\"");
        Log.e(TAG, "NV_ANDROID_SHELL_E2E_RESULT: {\"status\":\"FAIL\",\"detail\":\"" + escaped + "\"}");
        finish();
    }

    private static String dumpTree(View v) {
        final StringBuilder sb = new StringBuilder();
        dumpInto(v, sb, 0);
        return sb.toString();
    }

    private static void dumpInto(View v, StringBuilder sb, int depth) {
        if (sb.length() > 800) return;
        if (depth > 0) sb.append(';');
        sb.append(v.getClass().getSimpleName());
        if (v.getTag() != null) sb.append('#').append(v.getTag());
        if (v instanceof TextView) sb.append("='").append(((TextView) v).getText()).append('\'');
        if (v instanceof ViewGroup) {
            final ViewGroup vg = (ViewGroup) v;
            sb.append('[').append(vg.getChildCount()).append(']');
            for (int i = 0; i < vg.getChildCount(); i++) dumpInto(vg.getChildAt(i), sb, depth + 1);
        }
    }

    private static void layoutExact(View v, int wPx, int hPx) {
        v.measure(View.MeasureSpec.makeMeasureSpec(wPx, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(hPx, View.MeasureSpec.EXACTLY));
        v.layout(0, 0, wPx, hPx);
    }

    private static byte[] encodeEmptyMap() {
        final BinWriter w = new BinWriter(16);
        final long m = w.beginMap(0);
        w.end(m);
        return w.toByteArray();
    }

    private static byte[] encodeTickPayload(long tick) {
        final BinWriter w = new BinWriter(32);
        final long m = w.beginMap(1);
        w.writeMapKey("tick");
        w.writeI64(tick);
        w.end(m);
        return w.toByteArray();
    }

    private static long decodeValue(byte[] props) {
        if (props == null || props.length == 0) return -1L;
        final BinReader r = new BinReader(props);
        if (r.peekTag() != BinTag.MAP) return -1L;
        final BinReader.ReadMark map = r.beginMap();
        long value = -1L;
        for (int i = 0; i < map.count; i++) {
            final String k = r.readMapKey();
            if ("value1".equals(k)) value = r.readI64();
            else r.skipValue();
        }
        r.end(map);
        return value;
    }
}

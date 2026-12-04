package dev.nve.android;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Color;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.util.Log;
import android.util.TypedValue;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.TextView;

import dev.nve.host.generated.NveRuntimeAbi;
import dev.nve.linking.ActivityLinking;
import dev.nve.modules.canvas.NveCanvasAndroidComponent;
import dev.nve.modules.image.NveBitmapCache;
import dev.nve.modules.image.NveImageAndroidComponent;
import dev.nve.modules.svg.NveSvgAndroidComponent;
import dev.nve.modules.textinput.NveTextInputAndroidComponent;

/**
 * Standalone zero-Gradle Activity hosting an NVE app on native Android Views through
 * {@link NveAndroidViewSurface}: the bundled {@code libnve_app.so} (attached via
 * {@code nve_get_interface}, hot-reloadable), or a paired {@code nve pair} server when launched
 * with {@code pair_connect} / {@code nve://pair?endpoint=...}.
 */
public final class NveMainActivity extends Activity {
    private static final String TAG = "NveMainActivity";
    static final String EXTRA_PAIR_CONNECT = "pair_connect";
    static final String EXTRA_PAIR_TOKEN = "pair_token";

    private NveAndroidViewSurface surfaceView;
    private ActivityLinking linking;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        configureEdgeToEdge();

        // Registers Linking and replays this Activity's deep link (not a pairing intent) into the
        // fresh runtime, targeted at its own surface id.
        final Intent launchIntent = getIntent();
        final String[] pair = pairTarget(launchIntent);
        linking = ActivityLinking.onCreate(this, savedInstanceState, pair == null ? launchIntent : null);

        surfaceView = new NveAndroidViewSurface(this, linking.surfaceId());
        surfaceView.registerComponent(new NveImageAndroidComponent());
        surfaceView.registerComponent(new NveSvgAndroidComponent());
        surfaceView.registerComponent(new NveCanvasAndroidComponent());
        surfaceView.registerComponent(new NveTextInputAndroidComponent());
        surfaceView.setBackgroundColor(Color.rgb(15, 23, 42));
        surfaceView.setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        setContentView(surfaceView);

        final String what = pair != null ? pair[0] : getApplicationInfo().nativeLibraryDir + "/libnve_app.so";
        final int status = pair != null ? surfaceView.pair(what, pair[1]) : surfaceView.attachApp(what, false);
        if (status != NveRuntimeAbi.STATUS_OK) {
            final String err = surfaceView.lastError();
            Log.e(TAG, "Failed to start " + what + ": " + err);
            showError("Failed to start NVE:\n" + what + "\n" + err);
        }
    }

    /** {@code [uri, token]} from {@code pair_connect} / {@code pair_token} extras or an {@code nve://pair} link. */
    static String[] pairTarget(Intent intent) {
        if (intent == null) return null;
        String uri = trimmed(intent.getStringExtra(EXTRA_PAIR_CONNECT));
        String token = trimmed(intent.getStringExtra(EXTRA_PAIR_TOKEN));
        final Uri data = intent.getData();
        if (uri == null && data != null && "nve".equalsIgnoreCase(data.getScheme()) && "pair".equalsIgnoreCase(data.getHost())) {
            uri = trimmed(data.getQueryParameter("endpoint"));
            if (token == null) token = trimmed(data.getQueryParameter("token"));
        }
        return uri == null ? null : new String[] {uri, token == null ? "" : token};
    }

    private static String trimmed(String s) {
        return s == null || s.trim().isEmpty() ? null : s.trim();
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        if (surfaceView != null) {
            return surfaceView.dispatchActivityKeyEvent(event, () -> super.dispatchKeyEvent(event));
        }
        return super.dispatchKeyEvent(event);
    }

    private void showError(String message) {
        final TextView tv = new TextView(this);
        tv.setText(message);
        tv.setTextColor(Color.WHITE);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_DIP, 15f);
        final float d = getResources().getDisplayMetrics().density;
        final int pad = Math.round(20f * (d > 0f ? d : 1f));
        tv.setPadding(pad, pad, pad, pad);
        surfaceView.addView(tv, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
    }

    @SuppressWarnings("deprecation")
    private void configureEdgeToEdge() {
        final Window window = getWindow();
        if (window == null) return;
        window.setSoftInputMode(
                WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING
                        | WindowManager.LayoutParams.SOFT_INPUT_STATE_HIDDEN);
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false);
        } else {
            window.getDecorView().setSystemUiVisibility(
                    View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                            | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                            | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
        }
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        if (surfaceView == null || intent == null) return;
        final String[] pair = pairTarget(intent);
        if (pair != null) {
            surfaceView.pair(pair[0], pair[1]);
            return;
        }
        if (linking != null) linking.onNewIntent(intent);
    }

    @Override
    protected void onSaveInstanceState(Bundle outState) {
        super.onSaveInstanceState(outState);
        if (linking != null) linking.onSaveInstanceState(outState);
    }

    @Override
    public void onTrimMemory(int level) {
        super.onTrimMemory(level);
        NveBitmapCache.shared().onTrimMemory(level);
    }

    @Override
    public void onLowMemory() {
        super.onLowMemory();
        NveBitmapCache.shared().onLowMemory();
    }

    @Override
    protected void onDestroy() {
        if (surfaceView != null) {
            surfaceView.destroy();
            surfaceView = null;
        }
        if (linking != null) {
            // A configuration change keeps undrained deep links for the recreated runtime.
            linking.onDestroy(isChangingConfigurations());
            linking = null;
        }
        super.onDestroy();
    }
}

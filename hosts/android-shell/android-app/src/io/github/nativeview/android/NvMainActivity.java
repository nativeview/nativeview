package io.github.nativeview.android;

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

import io.github.nativeview.android.internal.NvKeyboardReveal;
import io.github.nativeview.android.internal.NvPrivacyScreen;
import io.github.nativeview.android.internal.NvSystemBars;
import io.github.nativeview.host.BinWriter;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.linking.ActivityLinking;
import io.github.nativeview.share.NativeShareHost;
import io.github.nativeview.splash.ActivitySplash;
import io.github.nativeview.webauth.ActivityWebAuth;
import io.github.nativeview.webauth.NativeWebAuthHost;
import io.github.nativeview.modules.canvas.NvCanvasAndroidComponent;
import io.github.nativeview.modules.image.NvImageAndroidComponent;
import io.github.nativeview.modules.svg.NvSvgAndroidComponent;
import io.github.nativeview.modules.textinput.NvTextInputAndroidComponent;

/**
 * Standalone zero-Gradle Activity hosting an NV app on native Android Views through
 * {@link NvAndroidViewSurface}: the bundled {@code libnv_app.so} (attached via
 * {@code nv_get_interface}, hot-reloadable), or a paired {@code nv pair} server when launched
 * with {@code pair_connect} / {@code nv://pair?endpoint=...}.
 */
public final class NvMainActivity extends Activity {
    private static final String TAG = "NvMainActivity";
    static final String EXTRA_PAIR_CONNECT = "pair_connect";
    static final String EXTRA_PAIR_TOKEN = "pair_token";
    static final String EXTRA_DEMO = "demo";
    static final String EXTRA_THEME = "theme";
    static final String EXTRA_CHROME = "chrome";
    static final String EXTRA_ROUTE = "route";

    private NvAndroidViewSurface surfaceView;
    private ActivityLinking linking;
    private ActivitySplash splash;
    private ActivityWebAuth webAuth;
    private Boolean privacyScreenOverride;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        configureEdgeToEdge();
        privacyScreenOverride = NvPrivacyScreen.restoreFromSavedState(this, savedInstanceState);

        // Load native JNI shell before Direct-FFI module hosts register (Linking, Share, WebAuth).
        try {
            System.loadLibrary("nv_android_shell");
        } catch (UnsatisfiedLinkError ignored) {
            // Unit/Robolectric environments without `libnv_android_shell.so` stay runnable.
        }

        // Registers Linking and replays this Activity's deep link (not a pairing intent) into the
        // fresh runtime, targeted at its own surface id.
        splash = ActivitySplash.onCreate(this, savedInstanceState);
        final Intent launchIntent = getIntent();
        if (launchIntent != null && launchIntent.getData() != null) {
            NativeWebAuthHost.deliverCallbackUriIfActive(launchIntent.getData());
        }
        webAuth = ActivityWebAuth.onCreate(this, launchIntent);
        final String[] pair = pairTarget(launchIntent);
        linking = ActivityLinking.onCreate(this, savedInstanceState, pair == null ? launchIntent : null);
        NativeShareHost.onHostCreate(this);

        surfaceView = new NvAndroidViewSurface(this, linking.surfaceId());
        surfaceView.registerComponent(new NvImageAndroidComponent());
        surfaceView.registerComponent(new NvSvgAndroidComponent());
        surfaceView.registerComponent(new NvCanvasAndroidComponent());
        surfaceView.registerComponent(new NvTextInputAndroidComponent());
        surfaceView.registerComponent(new io.github.nativeview.modules.button.NvButtonAndroidComponent()); surfaceView.registerComponent(new io.github.nativeview.modules.button.NvPressableAndroidComponent()); surfaceView.registerComponent(new io.github.nativeview.modules.checkbox.NvCheckboxAndroidComponent()); surfaceView.registerComponent(new io.github.nativeview.modules.slider.NvSliderAndroidComponent()); surfaceView.registerComponent(new io.github.nativeview.modules.select.NvSelectAndroidComponent()); surfaceView.registerComponent(new io.github.nativeview.modules.date_picker.NvDatePickerAndroidComponent()); surfaceView.registerComponent(new io.github.nativeview.modules.toggle.NvToggleAndroidComponent()); surfaceView.registerComponent(new io.github.nativeview.modules.progress.NvProgressAndroidComponent()); surfaceView.registerComponent(new io.github.nativeview.modules.segmented_control.NvSegmentedControlAndroidComponent()); surfaceView.registerComponent(new io.github.nativeview.modules.color_picker.NvColorPickerAndroidComponent()); surfaceView.registerComponent(new io.github.nativeview.modules.time_picker.NvTimePickerAndroidComponent()); surfaceView.registerComponent(new io.github.nativeview.modules.stepper.NvStepperAndroidComponent());
        surfaceView.registerComponent(new io.github.nativeview.modules.context_menu.NvContextMenuAndroidComponent());
        surfaceView.registerComponent(new io.github.nativeview.modules.glass.NvGlassAndroidComponent());
        surfaceView.registerComponent(new io.github.nativeview.modules.particles.NvParticlesAndroidComponent());
        surfaceView.registerComponent(new io.github.nativeview.modules.lottie.NvLottieAndroidComponent());
        surfaceView.registerComponent(new io.github.nativeview.modules.shader.NvShaderAndroidComponent());
        setContentView(NvSystemBars.wrapEdgeToEdge(this, surfaceView));

        final String what = pair != null ? pair[0] : getApplicationInfo().nativeLibraryDir + "/libnv_app.so";
        final int status = pair != null ? surfaceView.pair(what, pair[1]) : surfaceView.attachApp(what, false);
        if (status != NvRuntimeAbi.STATUS_OK) {
            if (splash != null) splash.forceHide();
            final String err = surfaceView.lastError();
            Log.e(TAG, "Failed to start " + what + ": " + err);
            showError("Failed to start NV:\n" + what + "\n" + err);
        } else {
            if (pair == null && !linking.isLaunchConsumed()) applyLaunchProps(launchIntent);
            if (splash != null) splash.notifyFirstFrame();
        }
    }

    private void applyLaunchProps(Intent intent) {
        if (surfaceView == null) return;
        final byte[] props = encodeLaunchProps(intent);
        if (props != null) {
            surfaceView.setPropsBytes(props);
        }
    }

    /** Encodes {@code demo}, {@code theme}, {@code chrome}, and {@code route} intent extras (or URI query params) as an {@code NvBinValue} map. */
    static byte[] encodeLaunchProps(Intent intent) {
        if (intent == null) return null;
        final Uri data = intent.getData();
        final boolean isPairUri = data != null && "nv".equalsIgnoreCase(data.getScheme())
                && "pair".equalsIgnoreCase(data.getHost());
        String demo = trimmed(intent.getStringExtra(EXTRA_DEMO));
        String theme = canonicalTheme(intent.getStringExtra(EXTRA_THEME));
        String chrome = canonicalChrome(intent.getStringExtra(EXTRA_CHROME));
        String route = trimmed(intent.getStringExtra(EXTRA_ROUTE));
        if (!isPairUri && data != null && data.isHierarchical()) {
            if (demo == null) demo = trimmed(data.getQueryParameter(EXTRA_DEMO));
            if (theme == null) theme = canonicalTheme(data.getQueryParameter(EXTRA_THEME));
            if (chrome == null) chrome = canonicalChrome(data.getQueryParameter(EXTRA_CHROME));
            if (route == null) route = trimmed(data.getQueryParameter(EXTRA_ROUTE));
        }
        final int count = (demo != null ? 1 : 0) + (theme != null ? 1 : 0)
                + (chrome != null ? 1 : 0) + (route != null ? 1 : 0);
        if (count == 0) return null;
        final BinWriter w = new BinWriter(64);
        final long mark = w.beginMap(count);
        if (demo != null) { w.writeMapKey(EXTRA_DEMO); w.writeStr(demo); }
        if (theme != null) { w.writeMapKey(EXTRA_THEME); w.writeStr(theme); }
        if (chrome != null) { w.writeMapKey(EXTRA_CHROME); w.writeStr(chrome); }
        if (route != null) { w.writeMapKey(EXTRA_ROUTE); w.writeStr(route); }
        w.end(mark);
        return w.toByteArray();
    }

    private static String canonicalTheme(String raw) {
        final String s = trimmed(raw);
        if (s == null) return null;
        if ("dark".equalsIgnoreCase(s)) return "dark";
        if ("light".equalsIgnoreCase(s)) return "light";
        return null;
    }

    private static String canonicalChrome(String raw) {
        final String s = trimmed(raw);
        if (s == null) return null;
        if ("full".equalsIgnoreCase(s)) return "full";
        if ("minimal".equalsIgnoreCase(s)) return "minimal";
        return null;
    }

    /** {@code [uri, token]} from {@code pair_connect} / {@code pair_token} extras or an {@code nv://pair} link. */
    static String[] pairTarget(Intent intent) {
        if (intent == null) return null;
        String uri = trimmed(intent.getStringExtra(EXTRA_PAIR_CONNECT));
        String token = trimmed(intent.getStringExtra(EXTRA_PAIR_TOKEN));
        final Uri data = intent.getData();
        if (uri == null && data != null && data.isHierarchical() && "nv".equalsIgnoreCase(data.getScheme()) && "pair".equalsIgnoreCase(data.getHost())) {
            uri = trimmed(data.getQueryParameter("endpoint"));
            if (uri == null && trimmed(data.getQueryParameter("host")) != null) {
                uri = trimmed(data.toString());
            }
            if (token == null) token = trimmed(data.getQueryParameter("token"));
        }
        return uri == null ? null : new String[] {uri, token == null ? "" : token};
    }

    private static String trimmed(String s) {
        return s == null || s.trim().isEmpty() ? null : s.trim();
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        return surfaceView != null
                ? surfaceView.dispatchActivityKeyEvent(event, () -> super.dispatchKeyEvent(event))
                : super.dispatchKeyEvent(event);
    }

    @SuppressWarnings("deprecation")
    @Override
    public void onBackPressed() {
        if (surfaceView == null || !surfaceView.handleBackPressed()) super.onBackPressed();
    }

    private void showError(String message) {
        surfaceView.setBackgroundColor(Color.rgb(15, 23, 42));
        final TextView tv = new TextView(this);
        tv.setText(message);
        tv.setTextIsSelectable(true);
        tv.setTextColor(Color.WHITE);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_DIP, 15f);
        tv.setFitsSystemWindows(true);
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
        NvKeyboardReveal.applyFromActivity(this);
        NvSystemBars.configureTransparentBars(this);
        if (Build.VERSION.SDK_INT >= 30) {
            final WindowManager.LayoutParams attrs = window.getAttributes();
            attrs.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
            window.setAttributes(attrs);
            window.setDecorFitsSystemWindows(false);
        } else {
            if (Build.VERSION.SDK_INT >= 28) {
                final WindowManager.LayoutParams attrs = window.getAttributes();
                attrs.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
                window.setAttributes(attrs);
            }
            window.getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                    | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
        }
    }

    @SuppressWarnings("deprecation")
    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        if (NativeShareHost.onHostActivityResult(requestCode, resultCode, data)) {
            return;
        }
        super.onActivityResult(requestCode, resultCode, data);
    }

    /** Enables or disables {@link WindowManager.LayoutParams#FLAG_SECURE} on this Activity window. */
    public void setPrivacyScreenEnabled(boolean enabled) {
        privacyScreenOverride = enabled;
        NvPrivacyScreen.setPrivacyScreenEnabled(this, enabled);
    }

    @Override
    protected void onPause() {
        if (webAuth != null) webAuth.onPause();
        else NativeWebAuthHost.onHostPauseIfActive();
        super.onPause();
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (surfaceView != null) surfaceView.repropagateWindowInsets();
        if (webAuth != null) webAuth.onResume();
        else NativeWebAuthHost.onHostResumeIfActive();
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        if (intent != null && intent.getData() != null) {
            final boolean handled = webAuth != null
                    ? webAuth.deliverCallbackUri(intent.getData())
                    : NativeWebAuthHost.deliverCallbackUriIfActive(intent.getData());
            if (handled) {
                return;
            }
        }
        if (surfaceView == null || intent == null) return;
        final String[] pair = pairTarget(intent);
        if (pair != null) {
            surfaceView.pair(pair[0], pair[1]);
            return;
        }
        applyLaunchProps(intent);
        if (linking != null) linking.onNewIntent(intent);
    }

    @Override
    protected void onSaveInstanceState(Bundle outState) {
        super.onSaveInstanceState(outState);
        if (linking != null) linking.onSaveInstanceState(outState);
        NvPrivacyScreen.saveToInstanceState(outState, privacyScreenOverride);
    }

    @Override
    public void onTrimMemory(int level) {
        super.onTrimMemory(level);
        if (surfaceView != null) surfaceView.onTrimMemory(level);
    }

    @Override
    public void onLowMemory() {
        super.onLowMemory();
        if (surfaceView != null) surfaceView.notifyMemoryPressure(NvAbi.MEMORY_PRESSURE_CRITICAL);
    }

    @Override
    protected void onDestroy() {
        if (surfaceView != null) {
            surfaceView.destroy();
            surfaceView = null;
        }
        if (webAuth != null) {
            webAuth.onDestroy();
            webAuth = null;
        }
        if (splash != null) {
            splash.onDestroy();
            splash = null;
        }
        if (linking != null) {
            // A configuration change keeps undrained deep links for the recreated runtime.
            linking.onDestroy(isChangingConfigurations());
            linking = null;
        }
        NativeShareHost.onHostDestroy(this);
        super.onDestroy();
    }
}

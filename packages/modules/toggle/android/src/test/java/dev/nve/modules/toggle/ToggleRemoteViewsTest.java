package dev.nve.modules.toggle;

import static org.junit.Assert.*;

import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.RemoteViews;
import android.widget.Switch;
import android.widget.TextView;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

@RunWith(RobolectricTestRunner.class)
public final class ToggleRemoteViewsTest {

    private static PendingIntent testIntent(Context ctx, int requestCode) {
        final Intent intent = new Intent("dev.nve.TEST_TOGGLE").setPackage(ctx.getPackageName());
        return PendingIntent.getBroadcast(
                ctx, requestCode, intent, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    @Test
    @Config(sdk = 34)
    public void api34InflatesNativeSwitchAndHonorsDisabled() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final int tint = 52 | (199 << 8) | (89 << 16) | (255 << 24);
        final ToggleModel enabled = new ToggleModel(true, false, "Wi-Fi", true, tint);

        final RemoteViews rv = ToggleRemoteViews.build(ctx, enabled, testIntent(ctx, 1));
        final View view = rv.apply(ctx, new FrameLayout(ctx));
        assertTrue(view instanceof Switch);
        final Switch sw = (Switch) view;
        assertTrue(sw.isChecked());
        assertTrue(sw.isEnabled());
        assertEquals("Wi-Fi", sw.getText().toString());

        final ToggleModel disabled = new ToggleModel(false, true, "Locked", false, 0);
        final View disabledView = ToggleRemoteViews.build(ctx, disabled, testIntent(ctx, 2))
                .apply(ctx, new FrameLayout(ctx));
        assertTrue(disabledView instanceof Switch);
        final Switch disabledSw = (Switch) disabledView;
        assertFalse(disabledSw.isChecked());
        assertFalse(disabledSw.isEnabled());
        assertEquals("Locked", disabledSw.getText().toString());
    }

    @Test
    @Config(sdk = 24)
    public void api24InflatesCompatLayoutWithClickIntentAndDisabledGuard() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final int tint = 52 | (199 << 8) | (89 << 16) | (255 << 24);
        final ToggleModel enabled = new ToggleModel(true, false, "Wi-Fi", true, tint);

        final View root = ToggleRemoteViews.build(ctx, enabled, testIntent(ctx, 3))
                .apply(ctx, new FrameLayout(ctx));
        assertFalse(root instanceof Switch);
        assertTrue(root.isEnabled());
        assertTrue(root.hasOnClickListeners());
        final TextView label = root.findViewById(R.id.nve_w_toggle_label);
        final TextView state = root.findViewById(R.id.nve_w_toggle_state);
        assertEquals("Wi-Fi", label.getText().toString());
        assertEquals("ON", state.getText().toString());

        // Disabled toggle omits click listener and disables root view.
        final ToggleModel disabled = new ToggleModel(false, true, "Locked", false, 0);
        final View disabledRoot = ToggleRemoteViews.build(ctx, disabled, testIntent(ctx, 4))
                .apply(ctx, new FrameLayout(ctx));
        assertFalse(disabledRoot.isEnabled());
        assertFalse(disabledRoot.hasOnClickListeners());
        final TextView disabledState = disabledRoot.findViewById(R.id.nve_w_toggle_state);
        assertEquals("OFF", disabledState.getText().toString());
    }
}

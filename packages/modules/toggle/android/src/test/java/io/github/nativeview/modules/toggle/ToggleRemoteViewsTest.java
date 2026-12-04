package io.github.nativeview.modules.toggle;

import static org.junit.Assert.*;

import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.res.ColorStateList;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.RemoteViews;
import android.widget.Switch;
import android.widget.TextView;
import io.github.nativeview.host.Rgba;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowApplication;

@RunWith(RobolectricTestRunner.class)
public final class ToggleRemoteViewsTest {

    private static PendingIntent testIntent(Context ctx, int requestCode) {
        final Intent intent = new Intent("io.github.nativeview.TEST_TOGGLE").setPackage(ctx.getPackageName());
        return PendingIntent.getBroadcast(
                ctx, requestCode, intent, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    @Test
    @Config(sdk = 34)
    public void api34InflatesNativeSwitchAndHonorsDisabled() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final int tint = 52 | (199 << 8) | (89 << 16) | (255 << 24);
        final ToggleModel enabled = new ToggleModel(true, false, "Wi-Fi", true, tint);

        final ShadowApplication shadowApp = Shadows.shadowOf(RuntimeEnvironment.getApplication());
        final int textArgb = 0xFF335577;

        final RemoteViews rv = ToggleRemoteViews.build(ctx, enabled, testIntent(ctx, 1), true, textArgb);
        final View view = rv.apply(ctx, new FrameLayout(ctx));
        assertTrue(view instanceof Switch);
        final Switch sw = (Switch) view;
        assertTrue(sw.isChecked());
        assertTrue(sw.isEnabled());
        assertEquals("Wi-Fi", sw.getText().toString());
        assertEquals(textArgb, sw.getCurrentTextColor());

        final ColorStateList trackTint = sw.getTrackTintList();
        assertNotNull(trackTint);
        assertEquals(
                Rgba.toArgb(tint),
                trackTint.getColorForState(new int[] {android.R.attr.state_checked}, 0));
        assertEquals(0xFF8E8E93, trackTint.getColorForState(new int[0], 0));

        // Enabled switch with PendingIntent attaches an OnCheckedChange response.
        final int beforeEnabled = shadowApp.getBroadcastIntents().size();
        sw.setChecked(false);
        assertEquals(beforeEnabled + 1, shadowApp.getBroadcastIntents().size());
        assertEquals("io.github.nativeview.TEST_TOGGLE", shadowApp.getBroadcastIntents().get(beforeEnabled).getAction());

        // Disabled switch omits response and untinted switch omits track tint list.
        final ToggleModel disabled = new ToggleModel(false, true, "Locked", false, 0);
        final View disabledView = ToggleRemoteViews.build(ctx, disabled, testIntent(ctx, 2))
                .apply(ctx, new FrameLayout(ctx));
        assertTrue(disabledView instanceof Switch);
        final Switch disabledSw = (Switch) disabledView;
        assertFalse(disabledSw.isChecked());
        assertFalse(disabledSw.isEnabled());
        assertEquals("Locked", disabledSw.getText().toString());
        assertNull(disabledSw.getTrackTintList());
        final int beforeDisabled = shadowApp.getBroadcastIntents().size();
        disabledSw.setChecked(true);
        assertEquals(beforeDisabled, shadowApp.getBroadcastIntents().size());

        // Enabled switch with toggleIntent == null attaches no response.
        final Switch noIntentSw = (Switch) ToggleRemoteViews.build(ctx, enabled, null)
                .apply(ctx, new FrameLayout(ctx));
        assertTrue(noIntentSw.isEnabled());
        final int beforeNull = shadowApp.getBroadcastIntents().size();
        noIntentSw.setChecked(false);
        assertEquals(beforeNull, shadowApp.getBroadcastIntents().size());
    }

    @Test
    @Config(sdk = 24)
    public void api24InflatesCompatLayoutWithClickIntentAndDisabledGuard() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final int tint = 52 | (199 << 8) | (89 << 16) | (255 << 24);
        final int textArgb = 0xFF335577;
        final ToggleModel enabled = new ToggleModel(true, false, "Wi-Fi", true, tint);

        final View root = ToggleRemoteViews.build(ctx, enabled, testIntent(ctx, 3), true, textArgb)
                .apply(ctx, new FrameLayout(ctx));
        assertFalse(root instanceof Switch);
        assertTrue(root.isEnabled());
        assertTrue(root.hasOnClickListeners());
        final TextView label = root.findViewById(R.id.nv_w_toggle_label);
        final TextView state = root.findViewById(R.id.nv_w_toggle_state);
        assertTrue(label.isEnabled());
        assertTrue(state.isEnabled());
        assertEquals("Wi-Fi", label.getText().toString());
        assertEquals("ON", state.getText().toString());
        assertEquals(textArgb, label.getCurrentTextColor());

        // Enabled toggle with toggleIntent == null omits click listener.
        final View noIntentRoot = ToggleRemoteViews.build(ctx, enabled, null)
                .apply(ctx, new FrameLayout(ctx));
        assertTrue(noIntentRoot.isEnabled());
        assertFalse(noIntentRoot.hasOnClickListeners());

        // Disabled toggle omits click listener and disables root plus child TextViews.
        final ToggleModel disabled = new ToggleModel(false, true, "Locked", false, 0);
        final View disabledRoot = ToggleRemoteViews.build(ctx, disabled, testIntent(ctx, 4))
                .apply(ctx, new FrameLayout(ctx));
        assertFalse(disabledRoot.isEnabled());
        assertFalse(disabledRoot.hasOnClickListeners());
        final TextView disabledLabel = disabledRoot.findViewById(R.id.nv_w_toggle_label);
        final TextView disabledState = disabledRoot.findViewById(R.id.nv_w_toggle_state);
        assertFalse(disabledLabel.isEnabled());
        assertFalse(disabledState.isEnabled());
        assertEquals("OFF", disabledState.getText().toString());
    }
}

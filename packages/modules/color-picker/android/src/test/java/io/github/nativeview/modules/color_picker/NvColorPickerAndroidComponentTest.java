package io.github.nativeview.modules.color_picker;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.DialogInterface;
import android.content.pm.ApplicationInfo;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.os.Looper;
import android.view.View;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.SeekBar;

import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.EventRingReader;
import io.github.nativeview.host.EventRingWriter;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.color_picker.generated.NvColorPickerTables;

import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.Shadows;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowDialog;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
public final class NvColorPickerAndroidComponentTest {
    private static final class ColorEv {
        final Key64 tableKey;
        final int eventId;
        final int nodeId;
        final int colorWord;

        ColorEv(Key64 tableKey, int eventId, int nodeId, int colorWord) {
            this.tableKey = tableKey;
            this.eventId = eventId;
            this.nodeId = nodeId;
            this.colorWord = colorWord;
        }
    }

    private static final class RecordingHost implements FrameHost {
        final List<ColorEv> events = new ArrayList<>();

        @Override
        public int send(EventWriter write) {
            final EventRingWriter w = new EventRingWriter(ByteBuffer.allocate(1024), 1);
            write.write(w);
            final byte[] raw = new byte[w.length()];
            System.arraycopy(w.buffer().array(), 0, raw, 0, raw.length);
            final EventRingReader r = new EventRingReader().attach(raw);
            for (int i = 0; i < r.count(); i++) {
                events.add(new ColorEv(r.table(i), r.event(i), r.node(i), r.payloadU32(i, 0)));
            }
            return 0;
        }

        @Override
        public boolean dispatchesSynchronously() {
            return true;
        }

        @Override
        public int scrollBy(int nodeId, float dx, float dy) {
            return 0;
        }

        @Override
        public long pressHit(float x, float y) {
            return 0L;
        }

        @Override
        public ByteBuffer resource(int id) {
            return null;
        }

        @Override
        public Key64 resourceKind() {
            return Key64.ZERO;
        }
    }

    private static NvSceneRenderer renderer(Activity activity) {
        final FrameLayout root = new FrameLayout(activity);
        activity.setContentView(root);
        final NvAndroidComponentRegistry reg = new NvAndroidComponentRegistry()
                .register(new NvColorPickerAndroidComponent());
        return new NvSceneRenderer(activity, root, 1f, reg);
    }

    @Test
    public void modelCodecAlphaNormalizationAndMeasureLeafMatchPolicy() {
        final int sample = ColorPickerModel.packRgba(0x0A, 0xBC, 0xEF, 0x80);
        assertEquals("#0abcef", ColorPickerModel.formatHexRgb(sample));
        assertEquals("#0abcef80", ColorPickerModel.formatHexRgba(sample));
        assertEquals("#0abcef", ColorPickerModel.formatPickerHex(sample, false));
        assertEquals("#0abcef80", ColorPickerModel.formatPickerHex(sample, true));
        assertEquals(ColorPickerModel.packRgba(0x0A, 0xBC, 0xEF, 0xFF),
                ColorPickerModel.encodeColorPayload(sample, false));
        assertEquals(sample, ColorPickerModel.encodeColorPayload(sample, true));

        final LeafMeasure.Input in = new LeafMeasure.Input();
        in.set(2, 0, Float.NaN, Float.NaN, Float.NaN, Float.NaN,
                NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT, NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT,
                0f, 0f, 0f, Float.NaN, 12f, 500, null, null);
        final float[] wh = new float[2];
        assertTrue(ColorPickerModel.measureLeaf(in, wh));
        assertEquals(44f, wh[0], 0.01f);
        assertEquals(32f, wh[1], 0.01f);
    }

    @Test
    public void mountsSwatchOpensDialogTogglesAlphaSliderEmitsChangeAndCommit() {
        final Activity activity = Robolectric.buildActivity(Activity.class).setup().get();
        activity.getApplicationInfo().flags |= ApplicationInfo.FLAG_SUPPORTS_RTL;
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(activity);

        final int translucentBlue = ColorPickerModel.packRgba(0x25, 0x63, 0xEB, 0x80);
        final TestScene s = new TestScene(12, 1L, 1)
                .node(2, 1, 0f, 0f, 140f, 32f)
                .node(3, 1, 0f, 40f, 44f, 32f)
                .node(4, 1, 0f, 80f, 44f, 32f)
                .node(5, 4, 2f, 2f, 20f, 20f)
                .layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL);
        s.table(NvColorPickerTables.ColorPicker.KEY, NvColorPickerTables.ColorPicker.WORDS, false)
                .set(2, NvColorPickerTables.ColorPicker.VALUE, translucentBlue)
                .set(2, NvColorPickerTables.ColorPicker.SUPPORTS_ALPHA, false)
                .set(2, NvColorPickerTables.ColorPicker.LABEL, "Fill")
                .set(3, NvColorPickerTables.ColorPicker.VALUE, translucentBlue)
                .set(3, NvColorPickerTables.ColorPicker.SUPPORTS_ALPHA, true)
                .set(4, NvColorPickerTables.ColorPicker.VALUE, translucentBlue);
        s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false)
                .set(2, NvTables.Visual.COLOR_SCHEME, NvTables.Values.ColorSchemeHint.DARK);
        s.primary(2, 0).primary(3, 0).primary(4, 0);

        r.apply(s.reader(), host);

        // Wide node (>= 100dp) renders inline hex readout + RTL; compact node (< 100dp) leaves text empty.
        final Button btnOpaque = (Button) r.viewOf(s.id(2));
        assertNotNull(btnOpaque);
        assertFalse(btnOpaque.isFocusableInTouchMode());
        assertEquals("Fill #2563eb", btnOpaque.getContentDescription());
        assertEquals("#2563eb", btnOpaque.getText().toString());
        assertEquals(View.LAYOUT_DIRECTION_RTL, btnOpaque.getLayoutDirection());

        final Button btnAlpha = (Button) r.viewOf(s.id(3));
        assertEquals("", btnAlpha.getText().toString());

        // Open opaque dark+RTL picker -> Alpha SeekBar absent, RTL propagated to dialog content.
        btnOpaque.performClick();
        final AlertDialog dlgOpaque = (AlertDialog) ShadowDialog.getLatestDialog();
        assertNotNull(dlgOpaque);
        assertTrue(dlgOpaque.isShowing());
        final View rootOpaque = dlgOpaque.getWindow().getDecorView();
        final View chR = rootOpaque.findViewWithTag("nv_channel_R");
        assertNotNull(chR);
        assertNull(rootOpaque.findViewWithTag("nv_channel_A"));
        assertEquals(View.LAYOUT_DIRECTION_RTL, ((View) chR.getParent()).getLayoutDirection());

        // Click first preset swatch twice -> deduplicates second identical CHANGE.
        final View preset0 = rootOpaque.findViewWithTag("nv_preset_0");
        assertNotNull(preset0);
        preset0.performClick();
        preset0.performClick();
        assertEquals(1, host.events.size());
        assertEquals(NvColorPickerTables.ColorPicker.Event.CHANGE, host.events.get(0).eventId);
        assertEquals(ColorPickerModel.PRESET_SWATCHES[0], host.events.get(0).colorWord);

        // Tap OK -> emits COMMIT with opaque red.
        dlgOpaque.getButton(DialogInterface.BUTTON_POSITIVE).performClick();
        Shadows.shadowOf(Looper.getMainLooper()).idle();
        assertEquals(2, host.events.size());
        assertEquals(NvColorPickerTables.ColorPicker.Event.COMMIT, host.events.get(1).eventId);
        assertEquals(ColorPickerModel.PRESET_SWATCHES[0], host.events.get(1).colorWord);

        // Reopen opaque picker and tap Cancel -> zero COMMIT dispatched.
        host.events.clear();
        btnOpaque.performClick();
        final AlertDialog dlgCancel = (AlertDialog) ShadowDialog.getLatestDialog();
        dlgCancel.getButton(DialogInterface.BUTTON_NEGATIVE).performClick();
        Shadows.shadowOf(Looper.getMainLooper()).idle();
        assertTrue(host.events.isEmpty());

        // Open alpha-enabled picker -> Alpha SeekBar present and emits preserved alpha.
        host.events.clear();
        btnAlpha.performClick();
        final AlertDialog dlgAlpha = (AlertDialog) ShadowDialog.getLatestDialog();
        assertNotNull(dlgAlpha);
        final View rootAlpha = dlgAlpha.getWindow().getDecorView();
        final SeekBar alphaBar = rootAlpha.findViewWithTag("nv_channel_A");
        assertNotNull(alphaBar);
        alphaBar.setProgress(0x40);
        assertEquals(1, host.events.size());
        assertEquals(NvColorPickerTables.ColorPicker.Event.CHANGE, host.events.get(0).eventId);
        assertEquals(ColorPickerModel.packRgba(0x25, 0x63, 0xEB, 0x40), host.events.get(0).colorWord);

        dlgAlpha.getButton(DialogInterface.BUTTON_POSITIVE).performClick();
        Shadows.shadowOf(Looper.getMainLooper()).idle();
        assertEquals(2, host.events.size());
        assertEquals(NvColorPickerTables.ColorPicker.Event.COMMIT, host.events.get(1).eventId);
        assertEquals(ColorPickerModel.packRgba(0x25, 0x63, 0xEB, 0x40), host.events.get(1).colorWord);

        // Node 4 with visual child defers to non-clickable FrameLayout and does not own native pointer.
        final View deferred = r.viewOf(s.id(4));
        assertTrue(deferred instanceof FrameLayout);
        assertFalse(deferred.isClickable());
        final NvColorPickerAndroidComponent probeComp = new NvColorPickerAndroidComponent();
        assertTrue(probeComp.ownsNativePointer(btnOpaque, NvColorPickerAndroidComponent.SUBTAG_BUTTON));
        btnOpaque.setEnabled(false);
        assertFalse(probeComp.ownsNativePointer(btnOpaque, NvColorPickerAndroidComponent.SUBTAG_BUTTON));
        btnOpaque.setEnabled(true);
        assertFalse(probeComp.ownsNativePointer(deferred, NvColorPickerAndroidComponent.SUBTAG_CONTAINER));

        // Hidpi compactHexMode swatch scales with density (3x density -> 24dp = 72px swatch, not clamped to 32px).
        final ColorSwatchDrawable hidpiSw = new ColorSwatchDrawable();
        final int solidRed = ColorPickerModel.packRgba(0xDC, 0x26, 0x26, 0xFF);
        hidpiSw.configure(
                0xFFFFFFFF, 0xFF94A3B8, solidRed, 0xFFFFFFFF, 0xFFCBD5E1,
                3f, 18f, 12f, 9f, true, true, false, 3f);
        hidpiSw.setBounds(0, 0, 420, 96);
        hidpiSw.draw(new Canvas(Bitmap.createBitmap(420, 96, Bitmap.Config.ARGB_8888)));
        assertEquals(72f, hidpiSw.swatchBounds().width(), 0.01f);
        assertEquals(72f, hidpiSw.swatchBounds().height(), 0.01f);

        // Extreme aspect-ratio translucent swatch bounds checkerboard tile count cleanly.
        final ColorSwatchDrawable wideSw = new ColorSwatchDrawable();
        wideSw.configure(0, 0xFFCBD5E1, translucentBlue, 0xFFFFFFFF, 0xFFCBD5E1, 1f, 0f, 4f, 0f, false);
        wideSw.setBounds(0, 0, 10000, 2);
        wideSw.draw(new Canvas(Bitmap.createBitmap(16, 4, Bitmap.Config.ARGB_8888)));
    }
}

package io.github.nativeview.modules.color_picker;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.DialogInterface;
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
        final RecordingHost host = new RecordingHost();
        final NvSceneRenderer r = renderer(activity);

        final int translucentBlue = ColorPickerModel.packRgba(0x25, 0x63, 0xEB, 0x80);
        final TestScene s = new TestScene(10, 1L, 1)
                .node(2, 1, 0f, 0f, 44f, 32f)
                .node(3, 1, 0f, 40f, 44f, 32f)
                .node(4, 1, 0f, 80f, 44f, 32f)
                .node(5, 4, 2f, 2f, 20f, 20f);
        s.table(NvColorPickerTables.ColorPicker.KEY, NvColorPickerTables.ColorPicker.WORDS, false)
                .set(2, NvColorPickerTables.ColorPicker.VALUE, translucentBlue)
                .set(2, NvColorPickerTables.ColorPicker.SUPPORTS_ALPHA, false)
                .set(2, NvColorPickerTables.ColorPicker.LABEL, "Fill")
                .set(3, NvColorPickerTables.ColorPicker.VALUE, translucentBlue)
                .set(3, NvColorPickerTables.ColorPicker.SUPPORTS_ALPHA, true)
                .set(4, NvColorPickerTables.ColorPicker.VALUE, translucentBlue);
        s.primary(2, 0).primary(3, 0).primary(4, 0);

        r.apply(s.reader(), host);

        final Button btnOpaque = (Button) r.viewOf(s.id(2));
        assertNotNull(btnOpaque);
        assertFalse(btnOpaque.isFocusableInTouchMode());
        assertEquals("Fill #2563eb", btnOpaque.getContentDescription());

        // Open opaque picker -> Alpha SeekBar must be absent.
        btnOpaque.performClick();
        final AlertDialog dlgOpaque = (AlertDialog) ShadowDialog.getLatestDialog();
        assertNotNull(dlgOpaque);
        assertTrue(dlgOpaque.isShowing());
        final View rootOpaque = dlgOpaque.getWindow().getDecorView();
        assertNotNull(rootOpaque.findViewWithTag("nv_channel_R"));
        assertNull(rootOpaque.findViewWithTag("nv_channel_A"));

        // Click first preset swatch (red) -> emits CHANGE with alpha clamped to 0xFF.
        final View preset0 = rootOpaque.findViewWithTag("nv_preset_0");
        assertNotNull(preset0);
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

        // Open alpha-enabled picker -> Alpha SeekBar present and emits preserved alpha.
        host.events.clear();
        final Button btnAlpha = (Button) r.viewOf(s.id(3));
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

        // Node 4 with visual child defers to FrameLayout.
        assertTrue(r.viewOf(s.id(4)) instanceof FrameLayout);
    }
}

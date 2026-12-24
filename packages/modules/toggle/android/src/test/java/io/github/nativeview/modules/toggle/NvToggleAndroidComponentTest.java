package io.github.nativeview.modules.toggle;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.Switch;
import android.widget.TextView;
import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.EventRingReader;
import io.github.nativeview.host.EventRingWriter;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.toggle.generated.NvToggleTables;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public final class NvToggleAndroidComponentTest {
    private static final class RecordingHost implements FrameHost {
        final List<Integer> pressNodeIds = new ArrayList<>();
        final List<Float> pressXs = new ArrayList<>();
        final List<Float> pressYs = new ArrayList<>();

        @Override
        public int send(EventWriter writer) {
            final EventRingWriter ring = new EventRingWriter(ByteBuffer.allocate(1024), 1);
            writer.write(ring);
            final byte[] raw = new byte[ring.length()];
            System.arraycopy(ring.buffer().array(), 0, raw, 0, raw.length);
            final EventRingReader reader = new EventRingReader().attach(raw);
            for (int i = 0; i < reader.count(); i++) {
                if (!reader.isRawPointer(i)
                        && NvAbi.TABLE_INTERACTION.equals(reader.table(i))
                        && reader.event(i) == NvAbi.INTERACTION_EVENT_PRESS) {
                    pressNodeIds.add(reader.node(i));
                    pressXs.add(reader.payloadF32(i, 0));
                    pressYs.add(reader.payloadF32(i, 1));
                }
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

    private static int packRgba(int r, int g, int b, int a) {
        return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
    }

    @Test
    public void paintsCheckedUncheckedTintAndDisabledAlpha() {
        final ToggleCanvasPainter painter = new ToggleCanvasPainter();

        final Bitmap checkedBmp = Bitmap.createBitmap(60, 32, Bitmap.Config.ARGB_8888);
        final int green = packRgba(34, 197, 94, 255);
        assertTrue(painter.draw(new Canvas(checkedBmp), 60f, 32f, 1f, true, false, true, green));
        assertEquals(Color.argb(255, 34, 197, 94), checkedBmp.getPixel(12, 16));
        assertEquals(Color.WHITE, checkedBmp.getPixel(44, 16));

        final Bitmap uncheckedBmp = Bitmap.createBitmap(60, 32, Bitmap.Config.ARGB_8888);
        assertTrue(painter.draw(new Canvas(uncheckedBmp), 60f, 32f, 1f, false, false, true, green));
        assertEquals(Color.WHITE, uncheckedBmp.getPixel(16, 16));
        assertEquals(96, Color.alpha(uncheckedBmp.getPixel(46, 16)));

        final Bitmap disabledBmp = Bitmap.createBitmap(60, 32, Bitmap.Config.ARGB_8888);
        assertTrue(painter.draw(new Canvas(disabledBmp), 60f, 32f, 1f, true, true, true, green));
        assertEquals(127, Color.alpha(disabledBmp.getPixel(12, 16)));
        assertNotEquals(Color.WHITE, disabledBmp.getPixel(44, 16));
    }

    @Test
    public void mountsRealAndroidSwitchAppliesTintLabelGuardsProgrammaticSyncAndDispatchesSinglePress() {
        final Context context = RuntimeEnvironment.getApplication();
        final NvAndroidComponentRegistry registry =
                new NvAndroidComponentRegistry().register(new NvToggleAndroidComponent());
        final NvSceneRenderer renderer = new NvSceneRenderer(context, new FrameLayout(context), 2f, registry);
        final RecordingHost host = new RecordingHost();
        final int green = packRgba(34, 197, 94, 255);

        final TestScene s1 = new TestScene(16, 1L, 1)
                .node(2, 1, 0f, 0f, 300f, 200f)
                .node(4, 2, 10f, 20f, 80f, 36f)
                .focusable(4);
        s1.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS, false)
                .set(4, NvToggleTables.Toggle.CHECKED, true)
                .set(4, NvToggleTables.Toggle.LABEL, "Airplane")
                .set(4, NvToggleTables.Toggle.TINT, green);
        s1.primary(4, 0);
        renderer.apply(s1.reader(), host);

        final View view = renderer.viewOf(s1.id(4));
        assertTrue("must mount real android.widget.Switch", view instanceof Switch);
        final Switch sw = (Switch) view;
        assertTrue(sw.isChecked());
        assertTrue(sw.isEnabled());
        assertTrue(sw.isFocusable());
        assertEquals("Switch text stays empty to avoid overflowing narrow rects", "", sw.getText().toString());
        assertEquals("label falls back to contentDescription", "Airplane", sw.getContentDescription().toString());
        assertEquals(1f, sw.getAlpha(), 0.001f);
        final ColorStateList trackTint = sw.getTrackTintList();
        assertNotNull(trackTint);
        assertEquals(
                Rgba.toArgb(green),
                trackTint.getColorForState(new int[] {android.R.attr.state_checked}, 0));
        assertNotNull(sw.getThumbTintList());
        assertEquals("programmatic initial setChecked fires zero presses", 0, host.pressNodeIds.size());

        // User click dispatches exactly one Press and keeps controlled state synced with Rust.
        assertTrue(sw.performClick());
        assertEquals(List.of(s1.id(4)), host.pressNodeIds);
        assertEquals(40f, host.pressXs.get(0), 0.1f);
        assertEquals(18f, host.pressYs.get(0), 0.1f);
        assertTrue("controlled Switch stays checked until Rust publishes next frame", sw.isChecked());

        // User thumb swipe (bypasses performClick) snaps back to controlled state and dispatches 1 Press.
        sw.setChecked(false);
        assertTrue("thumb swipe snaps back to Rust-controlled state", sw.isChecked());
        assertEquals("thumb swipe dispatches 1 Press", 2, host.pressNodeIds.size());
        assertEquals(s1.id(4), (int) host.pressNodeIds.get(1));

        // Delta frame flips checked -> false and clears label without firing recursive Press.
        final TestScene s2 = new TestScene(16, 2L, 1)
                .node(2, 1, 0f, 0f, 300f, 200f)
                .node(4, 2, 10f, 20f, 80f, 36f)
                .focusable(4);
        s2.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS, false)
                .set(4, NvToggleTables.Toggle.CHECKED, false)
                .set(4, NvToggleTables.Toggle.LABEL, "")
                .set(4, NvToggleTables.Toggle.TINT, green);
        s2.primary(4, 0);
        s2.setDirty(new int[] {4});
        renderer.apply(s2.reader(), host);

        assertSame("reuses native Switch across delta frames", sw, renderer.viewOf(s2.id(4)));
        assertFalse(sw.isChecked());
        assertNull("clearing label resets fallback contentDescription", sw.getContentDescription());
        assertEquals("programmatic delta setChecked fires zero extra presses", 2, host.pressNodeIds.size());

        // Explicit Accessibility.label is preserved and never overwritten by Toggle.label.
        final TestScene s3 = new TestScene(16, 3L, 1)
                .node(2, 1, 0f, 0f, 300f, 200f)
                .node(4, 2, 10f, 20f, 80f, 36f)
                .focusable(4);
        s3.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS, false)
                .set(4, NvToggleTables.Toggle.CHECKED, false)
                .set(4, NvToggleTables.Toggle.LABEL, "FallbackLabel");
        s3.table(NvTables.Accessibility.KEY, NvTables.Accessibility.WORDS, false)
                .set(4, NvTables.Accessibility.LABEL, "Explicit A11y");
        s3.primary(4, 0);
        s3.setDirty(new int[] {4});
        renderer.apply(s3.reader(), host);
        assertEquals("Explicit A11y", sw.getContentDescription().toString());
    }

    @Test
    public void honorsDisabledAncestorDisabledVisualOpacityAndResizeClamping() {
        final Context context = RuntimeEnvironment.getApplication();
        final NvAndroidComponentRegistry registry =
                new NvAndroidComponentRegistry().register(new NvToggleAndroidComponent());
        final NvSceneRenderer renderer = new NvSceneRenderer(context, new FrameLayout(context), 2f, registry);
        final RecordingHost host = new RecordingHost();

        final TestScene s1 = new TestScene(16, 1L, 1)
                .node(2, 1, 0f, 0f, 300f, 200f)
                .node(4, 2, 0f, 0f, 80f, 36f);
        s1.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS, false)
                .set(4, NvToggleTables.Toggle.CHECKED, true)
                .set(4, NvToggleTables.Toggle.DISABLED, true);
        s1.primary(4, 0);
        renderer.apply(s1.reader(), host);

        final Switch sw = (Switch) renderer.viewOf(s1.id(4));
        assertFalse(sw.isEnabled());
        assertEquals(0.5f, sw.getAlpha(), 0.001f);
        sw.performClick();
        assertEquals(0, host.pressNodeIds.size());
        assertTrue("disabled Switch keeps checked state unchanged", sw.isChecked());

        // Frame 2: ancestor Interaction.disabled + explicit Visual.opacity and border radius clamping.
        final TestScene s2 = new TestScene(16, 2L, 1)
                .node(2, 1, 0f, 0f, 300f, 200f)
                .node(4, 2, 0f, 0f, 80f, 36f);
        s2.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS, false)
                .set(4, NvToggleTables.Toggle.CHECKED, true)
                .set(4, NvToggleTables.Toggle.DISABLED, false);
        s2.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS, false)
                .set(2, NvTables.Interaction.DISABLED, true);
        s2.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false)
                .set(4, NvTables.Visual.OPACITY, 0.8f)
                .set(4, NvTables.Visual.BORDER_COLOR, packRgba(234, 179, 8, 255))
                .set(4, NvTables.Visual.BORDER_WIDTH, 2f)
                .set(4, NvTables.Visual.BORDER_RADIUS, 16f);
        s2.primary(4, 0);
        s2.setDirty(new int[] {2, 4});
        renderer.apply(s2.reader(), host);

        assertFalse("ancestor Interaction.disabled disables Switch", sw.isEnabled());
        assertEquals("explicit Visual.opacity overrides disabled alpha", 0.8f, sw.getAlpha(), 0.001f);
        assertTrue(sw.getBackground() instanceof GradientDrawable);
        final GradientDrawable bg = (GradientDrawable) sw.getBackground();
        sw.layout(0, 0, 40, 20);
        assertEquals("OnLayoutChangeListener clamps radius to half height", 10f, bg.getCornerRadius(), 0.1f);
        sw.performClick();
        sw.setChecked(false);
        assertEquals("disabled click and thumb swipe dispatch zero presses", 0, host.pressNodeIds.size());

        // Frame 3: negative Visual.opacity clamps cleanly to 0f.
        final TestScene s3 = new TestScene(16, 3L, 1)
                .node(2, 1, 0f, 0f, 300f, 200f)
                .node(4, 2, 0f, 0f, 80f, 36f);
        s3.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS, false)
                .set(4, NvToggleTables.Toggle.CHECKED, true);
        s3.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false)
                .set(4, NvTables.Visual.OPACITY, -0.25f);
        s3.primary(4, 0);
        s3.setDirty(new int[] {4});
        renderer.apply(s3.reader(), host);
        assertEquals("negative Visual.opacity clamped to 0", 0f, sw.getAlpha(), 0.001f);
    }

    @Test
    public void defersToChildHostingFrameLayoutWhenVisualChildrenExistAndResyncsOnDeltas() {
        final Context context = RuntimeEnvironment.getApplication();
        final NvAndroidComponentRegistry registry =
                new NvAndroidComponentRegistry().register(new NvToggleAndroidComponent());
        final NvSceneRenderer renderer = new NvSceneRenderer(context, new FrameLayout(context), 1f, registry);
        final RecordingHost host = new RecordingHost();

        // Frame 1: non-visual children only (display:none, inline, hoisted overlay) -> mounts Switch!
        final TestScene s1 = new TestScene(16, 1L, 1)
                .node(2, 1, 0f, 0f, 60f, 32f)
                .node(3, 2, 0f, 0f, 10f, 10f)
                .node(4, 2, 0f, 0f, 10f, 10f)
                .node(5, 2, 0f, 0f, 10f, 10f)
                .node(6, 2, 0f, 0f, 10f, 10f)
                .boxKind(3, NvRuntimeAbi.BOX_KIND_NONE)
                .boxKind(4, NvRuntimeAbi.BOX_KIND_NONE)
                .inline(5)
                .overlay(6, 0f, 0f, 10f, 10f, 0, 1, 0);
        s1.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS, false)
                .set(2, NvToggleTables.Toggle.CHECKED, true);
        s1.primary(2, 0);
        renderer.apply(s1.reader(), host);

        assertTrue(
                "mounts native Switch when only non-visual/inline/hoisted children exist",
                renderer.viewOf(s1.id(2)) instanceof Switch);

        // Frame 2: child-only dirty = {3} makes child 3 visible -> switches parent to FrameLayout!
        final TestScene s2 = new TestScene(16, 2L, 1)
                .node(2, 1, 0f, 0f, 60f, 32f)
                .node(3, 2, 0f, 0f, 40f, 20f)
                .node(4, 2, 0f, 0f, 10f, 10f)
                .boxKind(4, NvRuntimeAbi.BOX_KIND_NONE);
        s2.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS, false)
                .set(2, NvToggleTables.Toggle.CHECKED, true);
        s2.table(NvTables.Text.KEY, NvTables.Text.WORDS, false)
                .set(3, NvTables.Text.TEXT, "CustomKnob");
        s2.primary(2, 0);
        s2.setDirty(new int[] {3});
        renderer.apply(s2.reader(), host);

        final View container = renderer.viewOf(s2.id(2));
        assertTrue("visual child switches parent to FrameLayout", container instanceof FrameLayout);
        final FrameLayout frame = (FrameLayout) container;
        assertTrue(frame.getChildCount() >= 1);
        assertTrue(frame.getChildAt(0) instanceof TextView);
        assertEquals("CustomKnob", ((TextView) frame.getChildAt(0)).getText().toString());
        assertTrue(frame.performClick());
        assertEquals(List.of(s2.id(2)), host.pressNodeIds);

        // Frame 3: table-only Layout.DISPLAY=NONE on child 3 (dirty = empty) -> switches back to Switch!
        final TestScene s3 = new TestScene(16, 3L, 1)
                .node(2, 1, 0f, 0f, 60f, 32f)
                .node(3, 2, 0f, 0f, 40f, 20f)
                .node(4, 2, 0f, 0f, 10f, 10f)
                .boxKind(3, NvRuntimeAbi.BOX_KIND_NONE)
                .boxKind(4, NvRuntimeAbi.BOX_KIND_NONE);
        s3.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS, false)
                .set(2, NvToggleTables.Toggle.CHECKED, true);
        s3.primary(2, 0);
        final PackedTable layout3 = s3.table(NvTables.Layout.KEY, NvTables.Layout.WORDS, false);
        layout3.set(3, NvTables.Layout.DISPLAY, NvTables.Values.Display.NONE).dirtyOwners(s3.id(3));
        s3.setDirty(new int[0]);
        renderer.apply(s3.reader(), host);

        assertTrue(
                "Layout table-only dirty owner switches parent back to native Switch",
                renderer.viewOf(s3.id(2)) instanceof Switch);

        // Frame 4: table-only Layout.DISPLAY=FLEX on child 4 (dirty = empty) -> defers to FrameLayout again!
        final TestScene s4 = new TestScene(16, 4L, 1)
                .node(2, 1, 0f, 0f, 60f, 32f)
                .node(3, 2, 0f, 0f, 40f, 20f)
                .node(4, 2, 0f, 0f, 10f, 10f)
                .boxKind(3, NvRuntimeAbi.BOX_KIND_NONE);
        s4.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS, false)
                .set(2, NvToggleTables.Toggle.CHECKED, true);
        s4.primary(2, 0);
        s4.table(NvTables.Layout.KEY, NvTables.Layout.WORDS, false)
                .set(3, NvTables.Layout.DISPLAY, NvTables.Values.Display.NONE)
                .set(4, NvTables.Layout.DISPLAY, NvTables.Values.Display.FLEX)
                .dirtyOwners(s4.id(4));
        s4.setDirty(new int[0]);
        renderer.apply(s4.reader(), host);

        assertTrue(
                "Layout table-only FLEX restores FrameLayout deferral",
                renderer.viewOf(s4.id(2)) instanceof FrameLayout);
    }
}

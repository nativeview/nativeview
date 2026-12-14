package io.github.nativeview.modules.widgets;

import static org.junit.Assert.*;

import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.drawable.ColorDrawable;
import android.os.Parcel;
import android.text.Spanned;
import android.text.TextUtils;
import android.text.style.StyleSpan;
import android.util.SizeF;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.RemoteViews;
import android.widget.Switch;
import android.widget.TextView;
import io.github.nativeview.host.PackedSceneBuilder;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.linking.generated.NvLinkingTables;
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables;
import io.github.nativeview.modules.datetext.generated.NvDateTextTables;
import io.github.nativeview.modules.gauge.generated.NvGaugeTables;
import io.github.nativeview.modules.progress.generated.NvProgressTables;
import io.github.nativeview.modules.toggle.generated.NvToggleTables;
import io.github.nativeview.modules.widgets.generated.NvWidgetsTables;
import io.github.nativeview.host.generated.NvTables;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.Map;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.annotation.Config;

@RunWith(RobolectricTestRunner.class)
public final class WidgetRemoteViewsLowererTest {

    private static final int[] ALL_TEMPLATES = {
        R.layout.nv_w_root_col,
        R.layout.nv_w_root_row,
        R.layout.nv_w_root_frame,
        R.layout.nv_w_root_card,
        R.layout.nv_w_col_start,
        R.layout.nv_w_col_center,
        R.layout.nv_w_col_end,
        R.layout.nv_w_col_wrap_start,
        R.layout.nv_w_col_wrap_center,
        R.layout.nv_w_col_wrap_end,
        R.layout.nv_w_col_weight_start,
        R.layout.nv_w_col_weight_center,
        R.layout.nv_w_col_weight_end,
        R.layout.nv_w_row_start,
        R.layout.nv_w_row_center,
        R.layout.nv_w_row_end,
        R.layout.nv_w_row_wrap_start,
        R.layout.nv_w_row_wrap_center,
        R.layout.nv_w_row_wrap_end,
        R.layout.nv_w_row_weight_start,
        R.layout.nv_w_row_weight_center,
        R.layout.nv_w_row_weight_end,
        R.layout.nv_w_frame_match_w,
        R.layout.nv_w_overlay_col,
        R.layout.nv_w_overlay_row,
        R.layout.nv_w_card_bordered_col,
        R.layout.nv_w_card_bordered_row,
        R.layout.nv_w_card_bordered_frame,
        R.layout.nv_w_badge_top_start,
        R.layout.nv_w_badge_top_end,
        R.layout.nv_w_badge_bottom_start,
        R.layout.nv_w_badge_bottom_end,
        R.layout.nv_w_spacer_h,
        R.layout.nv_w_spacer_v,
        R.layout.nv_w_gap_h_4,
        R.layout.nv_w_gap_h_8,
        R.layout.nv_w_gap_h_12,
        R.layout.nv_w_gap_h_16,
        R.layout.nv_w_gap_v_4,
        R.layout.nv_w_gap_v_8,
        R.layout.nv_w_gap_v_12,
        R.layout.nv_w_gap_v_16,
        R.layout.nv_w_text_start,
        R.layout.nv_w_text_center,
        R.layout.nv_w_text_end,
        R.layout.nv_w_image_fit,
        R.layout.nv_w_image_crop,
        R.layout.nv_w_button_row,
        R.layout.nv_w_button_col,
        R.layout.nv_w_separator_h,
        R.layout.nv_w_separator_v,
    };

    private static int rgba(int r, int g, int b, int a) {
        return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
    }

    private static int lengthPt(float dp) {
        return Float.floatToRawIntBits(dp) & ~3;
    }

    private static int measureViewGroupDepth(View view) {
        if (!(view instanceof ViewGroup)) return 0;
        final ViewGroup vg = (ViewGroup) view;
        int maxChild = 0;
        for (int i = 0; i < vg.getChildCount(); i++) {
            maxChild = Math.max(maxChild, measureViewGroupDepth(vg.getChildAt(i)));
        }
        return 1 + maxChild;
    }

    private static TextView findFirstText(View view) {
        if (view instanceof TextView) return (TextView) view;
        if (view instanceof ViewGroup) {
            final ViewGroup vg = (ViewGroup) view;
            for (int i = 0; i < vg.getChildCount(); i++) {
                final TextView found = findFirstText(vg.getChildAt(i));
                if (found != null) return found;
            }
        }
        return null;
    }

    @Test
    @Config(sdk = 24)
    public void allTemplatesInflateCleanlyOnApi24() {
        assertAllTemplatesInflate();
    }

    @Test
    @Config(sdk = 34)
    public void allTemplatesInflateCleanlyOnApi34() {
        assertAllTemplatesInflate();
    }

    private static RemoteViews parcelRoundTrip(RemoteViews rv) {
        final Parcel parcel = Parcel.obtain();
        try {
            rv.writeToParcel(parcel, 0);
            parcel.setDataPosition(0);
            return RemoteViews.CREATOR.createFromParcel(parcel);
        } finally {
            parcel.recycle();
        }
    }

    private void assertAllTemplatesInflate() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final FrameLayout parent = new FrameLayout(ctx);
        assertEquals(51, ALL_TEMPLATES.length);
        for (int layoutRes : ALL_TEMPLATES) {
            final RemoteViews rv = parcelRoundTrip(new RemoteViews(ctx.getPackageName(), layoutRes));
            final View inflated = rv.apply(ctx, parent);
            assertNotNull("Failed to inflate layout " + layoutRes, inflated);
        }
    }

    @Test
    @Config(sdk = 24)
    public void depthCapEnforcedAndInflatesOnApi24() {
        assertDepthCapEnforced();
    }

    @Test
    @Config(sdk = 34)
    public void depthCapEnforcedAndInflatesOnApi34() {
        assertDepthCapEnforced();
    }

    private void assertDepthCapEnforced() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final PackedSceneBuilder b = new PackedSceneBuilder(15, 1L, 1);
        final PackedTable visual = b.table(NvTables.Visual.KEY, 0, NvTables.Visual.WORDS, true);
        visual.set(1, NvTables.Visual.BACKGROUND, rgba(20, 40, 60, 255));
        for (int i = 2; i <= 12; i++) {
            b.node(i, i - 1, 0f, 0f, 100f, 40f);
            visual.set(i, NvTables.Visual.BACKGROUND, rgba(20 * i, 40, 60, 255));
        }
        b.node(13, 12, 0f, 0f, 100f, 20f);
        final PackedTable text = b.table(NvTables.Text.KEY, 1, NvTables.Text.WORDS, false);
        text.set(13, NvTables.Text.TEXT, "Too Deep");

        final SceneReader reader = new SceneReader().attach(b.header(), b.slabs());
        final WidgetRemoteViewsLowerer lowerer = new WidgetRemoteViewsLowerer();
        final WidgetRemoteViewsLowerer.LowerResult res =
                lowerer.lowerWithStats(ctx, reader, 42, 1700000000L, 1700000000_000L, 1000L, false, null);

        assertTrue("Expected depth cap to trigger on 12-level chain", res.depthCapped);
        assertTrue("Emitted depth must be <= 8, got " + res.maxDepthEmitted,
                res.maxDepthEmitted <= WidgetTypes.MAX_WIDGET_DEPTH);
        final View root = parcelRoundTrip(res.remoteViews).apply(ctx, new FrameLayout(ctx));
        assertNotNull(root);
        assertTrue("Inflated ViewGroup depth must stay <= 9", measureViewGroupDepth(root) <= 9);
    }

    @Test
    @Config(sdk = 34)
    public void toggleSkipsFallbackChildrenAndInflatesNativeSwitchOnApi34() {
        assertToggleSkipsChildren(true);
    }

    @Test
    @Config(sdk = 24)
    public void toggleSkipsFallbackChildrenAndInflatesCompatOnApi24() {
        assertToggleSkipsChildren(false);
    }

    private void assertToggleSkipsChildren(boolean expectNativeSwitch) {
        final Context ctx = RuntimeEnvironment.getApplication();
        final PackedSceneBuilder b = new PackedSceneBuilder(6, 1L, 1);
        b.node(2, 1, 0f, 0f, 120f, 40f);
        // Attach a fallback child under toggle that MUST be skipped unconditionally.
        b.node(3, 2, 0f, 0f, 80f, 20f);

        final PackedTable toggle = b.table(NvToggleTables.Toggle.KEY, 0, NvToggleTables.Toggle.WORDS, false);
        toggle.set(2, NvToggleTables.Toggle.CHECKED, true);
        toggle.set(2, NvToggleTables.Toggle.DISABLED, false);
        toggle.set(2, NvToggleTables.Toggle.LABEL, "Sync Now");

        final PackedTable action = b.table(NvWidgetsTables.WidgetAction.KEY, 1, NvWidgetsTables.WidgetAction.WORDS, false);
        action.set(2, NvWidgetsTables.WidgetAction.ACTION_ID, 0x11L);
        action.set(2, NvWidgetsTables.WidgetAction.ACTION_SCHEMA_HASH, 0x22L);
        action.set(2, NvWidgetsTables.WidgetAction.ACTION_FLAGS, WidgetTypes.WIDGET_ACTION_TAKES_TOGGLE_BOOL);
        action.set(2, NvWidgetsTables.WidgetAction.ROUTE, "");

        final PackedTable text = b.table(NvTables.Text.KEY, 2, NvTables.Text.WORDS, false);
        text.set(3, NvTables.Text.TEXT, "FALLBACK_MUST_NOT_APPEAR");

        final SceneReader reader = new SceneReader().attach(b.header(), b.slabs());
        final View root = new WidgetRemoteViewsLowerer()
                .lower(ctx, reader, 7, 1700000000L, null)
                .apply(ctx, new FrameLayout(ctx));
        assertTrue(root instanceof ViewGroup);
        final View child = ((ViewGroup) root).getChildAt(0);
        if (expectNativeSwitch) {
            assertTrue("Expected Switch on API 34", child instanceof Switch);
            assertEquals("Sync Now", ((Switch) child).getText().toString());
            assertTrue(((Switch) child).isChecked());
        } else {
            assertFalse("API 24 must use compat layout", child instanceof Switch);
            final TextView tv = findFirstText(child);
            assertNotNull(tv);
            assertEquals("Sync Now", tv.getText().toString());
        }
        assertFalse("Fallback text must be skipped", dumpAllText(root).contains("FALLBACK_MUST_NOT_APPEAR"));
    }

    @Test
    @Config(sdk = 34)
    public void boldItalicTextSpansAndBakedEllipsizeInflateCleanly() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final PackedSceneBuilder b = new PackedSceneBuilder(4, 1L, 1);
        b.node(2, 1, 0f, 0f, 120f, 24f);

        final PackedTable text = b.table(NvTables.Text.KEY, 0, NvTables.Text.WORDS, false);
        text.set(2, NvTables.Text.TEXT, "Headline");

        final PackedTable typo = b.table(NvTables.Typography.KEY, 1, NvTables.Typography.WORDS, false);
        typo.set(2, NvTables.Typography.COLOR, rgba(10, 20, 30, 255));
        typo.set(2, NvTables.Typography.FONT_SIZE, 18f);
        typo.set(2, NvTables.Typography.FONT_WEIGHT, 700);
        typo.set(2, NvTables.Typography.MAX_LINES, 2);
        typo.set(2, NvTables.Typography.FONT_STYLE, NvTables.Values.FontStyle.ITALIC);
        typo.set(2, NvTables.Typography.TEXT_ALIGN, NvTables.Values.TextAlign.CENTER);

        final SceneReader reader = new SceneReader().attach(b.header(), b.slabs());
        final View root = new WidgetRemoteViewsLowerer()
                .lower(ctx, reader, 1, 1700000000L, null)
                .apply(ctx, new FrameLayout(ctx));

        final TextView tv = findFirstText(root);
        assertNotNull(tv);
        assertEquals("Headline", tv.getText().toString());
        assertEquals(TextUtils.TruncateAt.END, tv.getEllipsize());
        assertTrue(tv.getText() instanceof Spanned);
        final StyleSpan[] spans = ((Spanned) tv.getText()).getSpans(0, tv.getText().length(), StyleSpan.class);
        assertEquals(1, spans.length);
    }

    @Test
    @Config(sdk = 34)
    public void pendingIntentsAreDistinctAcrossButtonsAndWidgets() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final PackedSceneBuilder b = new PackedSceneBuilder(5, 1L, 1);
        b.node(2, 1, 0f, 0f, 80f, 36f);
        b.node(3, 1, 0f, 40f, 80f, 36f);

        final PackedTable text = b.table(NvTables.Text.KEY, 0, NvTables.Text.WORDS, false);
        text.set(2, NvTables.Text.TEXT, "Btn A");
        text.set(3, NvTables.Text.TEXT, "Btn B");

        final PackedTable action = b.table(NvWidgetsTables.WidgetAction.KEY, 1, NvWidgetsTables.WidgetAction.WORDS, false);
        action.set(2, NvWidgetsTables.WidgetAction.ACTION_ID, 99L);
        action.set(2, NvWidgetsTables.WidgetAction.ACTION_SCHEMA_HASH, 123L);
        action.set(2, NvWidgetsTables.WidgetAction.ROUTE, "");
        action.set(2, NvWidgetsTables.WidgetAction.PAYLOAD, 1);

        action.set(3, NvWidgetsTables.WidgetAction.ACTION_ID, 99L);
        action.set(3, NvWidgetsTables.WidgetAction.ACTION_SCHEMA_HASH, 123L);
        action.set(3, NvWidgetsTables.WidgetAction.ROUTE, "");
        action.set(3, NvWidgetsTables.WidgetAction.PAYLOAD, 2);

        final Map<Integer, byte[]> resMap = new HashMap<>();
        resMap.put(1, WidgetWireCodec.encodeCanonicalActionPayload(new byte[] {0x0A}));
        resMap.put(2, WidgetWireCodec.encodeCanonicalActionPayload(new byte[] {0x0B}));

        final SceneReader reader = new SceneReader().attach(b.header(), b.slabs());
        final View root = new WidgetRemoteViewsLowerer()
                .lower(ctx, reader, 100, 1700000000L, resMap::get)
                .apply(ctx, new FrameLayout(ctx));
        final ViewGroup vg = (ViewGroup) root;
        assertEquals(2, vg.getChildCount());
        assertTrue(vg.getChildAt(0).hasOnClickListeners());
        assertTrue(vg.getChildAt(1).hasOnClickListeners());

        final PendingIntent piNode2 = PendingIntent.getBroadcast(
                ctx,
                WidgetWireCodec.requestCodeFor(100, 2, 99L),
                new Intent(ctx, NvWidgetActionReceiver.class)
                        .setAction(NvWidgetActionReceiver.ACTION_WIDGET_DISPATCH)
                        .setData(android.net.Uri.parse(WidgetWireCodec.actionDataUri(100, 99L, 2))),
                PendingIntent.FLAG_NO_CREATE | PendingIntent.FLAG_IMMUTABLE);
        final PendingIntent piNode3 = PendingIntent.getBroadcast(
                ctx,
                WidgetWireCodec.requestCodeFor(100, 3, 99L),
                new Intent(ctx, NvWidgetActionReceiver.class)
                        .setAction(NvWidgetActionReceiver.ACTION_WIDGET_DISPATCH)
                        .setData(android.net.Uri.parse(WidgetWireCodec.actionDataUri(100, 99L, 3))),
                PendingIntent.FLAG_NO_CREATE | PendingIntent.FLAG_IMMUTABLE);
        assertNotNull(piNode2);
        assertNotNull(piNode3);
        assertNotEquals(piNode2, piNode3);
        assertArrayEquals(
                new byte[] {0x0A},
                Shadows.shadowOf(piNode2).getSavedIntent().getByteArrayExtra(NvWidgetActionReceiver.EXTRA_PAYLOAD));
        assertArrayEquals(
                new byte[] {0x0B},
                Shadows.shadowOf(piNode3).getSavedIntent().getByteArrayExtra(NvWidgetActionReceiver.EXTRA_PAYLOAD));
    }

    @Test
    @Config(sdk = 24)
    public void adaptiveColorPrecedenceAndNightModeOnApi24() {
        final Context base = RuntimeEnvironment.getApplication();
        final Configuration nightCfg = new Configuration(base.getResources().getConfiguration());
        nightCfg.uiMode = (nightCfg.uiMode & ~Configuration.UI_MODE_NIGHT_MASK) | Configuration.UI_MODE_NIGHT_YES;
        final Context nightCtx = base.createConfigurationContext(nightCfg);

        final int lightFixed = rgba(250, 250, 250, 255);
        final int darkCustom = rgba(18, 18, 22, 255);

        final WidgetAdaptiveColors.ResolvedColor sys = WidgetAdaptiveColors.resolveSlot(
                base, NvAdaptivePaintTables.Values.SystemColor.ACCENT, true, darkCustom, lightFixed);
        assertEquals(WidgetAdaptiveColors.Mode.SYSTEM, sys.mode);
        assertNotEquals(sys.lightArgb, sys.darkArgb);

        final WidgetAdaptiveColors.ResolvedColor pair = WidgetAdaptiveColors.resolveSlot(
                base, NvAdaptivePaintTables.Values.SystemColor.NONE, true, darkCustom, lightFixed);
        assertEquals(WidgetAdaptiveColors.Mode.DYNAMIC_PAIR, pair.mode);
        assertEquals(Color.rgb(250, 250, 250), pair.argbFor(WidgetAdaptiveColors.isNightMode(base)));
        assertEquals(Color.rgb(18, 18, 22), pair.argbFor(WidgetAdaptiveColors.isNightMode(nightCtx)));

        final RemoteViews rv = new RemoteViews(nightCtx.getPackageName(), R.layout.nv_w_root_col);
        WidgetAdaptiveColors.applyBackground(nightCtx, rv, R.id.nv_w_container, pair);
        final View view = rv.apply(nightCtx, new FrameLayout(nightCtx));
        assertTrue(view.getBackground() instanceof ColorDrawable);
        assertEquals(Color.rgb(18, 18, 22), ((ColorDrawable) view.getBackground()).getColor());
    }

    @Test
    @Config(sdk = 34)
    public void adaptiveColorsAndResponsiveMapWorkOnApi34() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final WidgetAdaptiveColors.ResolvedColor sys =
                WidgetAdaptiveColors.resolveSystemRole(ctx, NvAdaptivePaintTables.Values.SystemColor.SURFACE_BASE);
        assertEquals(WidgetAdaptiveColors.Mode.SYSTEM, sys.mode);

        final RemoteViews smallRv = new RemoteViews(ctx.getPackageName(), R.layout.nv_w_root_col);
        WidgetAdaptiveColors.applyBackground(ctx, smallRv, R.id.nv_w_container, sys);
        assertNotNull(smallRv.apply(ctx, new FrameLayout(ctx)));

        final RemoteViews medRv = new RemoteViews(ctx.getPackageName(), R.layout.nv_w_root_row);
        final Map<SizeF, RemoteViews> map = new LinkedHashMap<>();
        map.put(new SizeF(140f, 120f), smallRv);
        map.put(new SizeF(280f, 120f), medRv);
        assertNotNull(WidgetRemoteViewsLowerer.buildResponsive(map));
    }

    @Test
    @Config(sdk = 24)
    public void api24GapUsesQuantizedSpacersAndPrivacyRedactsWhenLocked() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final PackedSceneBuilder b = new PackedSceneBuilder(5, 1L, 1);
        b.node(2, 1, 0f, 0f, 100f, 20f);
        b.node(3, 1, 0f, 28f, 100f, 20f);

        final PackedTable layout = b.table(NvTables.Layout.KEY, 0, NvTables.Layout.WORDS, true);
        layout.set(1, NvTables.Layout.ROW_GAP, lengthPt(8f));

        final PackedTable text = b.table(NvTables.Text.KEY, 1, NvTables.Text.WORDS, false);
        text.set(2, NvTables.Text.TEXT, "Secret 1234");
        text.set(3, NvTables.Text.TEXT, "Public");

        final PackedTable style = b.table(NvWidgetsTables.WidgetStyle.KEY, 2, NvWidgetsTables.WidgetStyle.WORDS, false);
        style.set(2, NvWidgetsTables.WidgetStyle.STYLE_FLAGS, WidgetTypes.WIDGET_STYLE_PRIVACY_SENSITIVE);

        final SceneReader reader = new SceneReader().attach(b.header(), b.slabs());
        final View lockedRoot = new WidgetRemoteViewsLowerer()
                .lowerWithStats(ctx, reader, 5, 1700000000L, 1700000000_000L, 1000L, true, null)
                .remoteViews
                .apply(ctx, new FrameLayout(ctx));
        assertTrue(lockedRoot instanceof LinearLayout);
        final LinearLayout ll = (LinearLayout) lockedRoot;
        assertEquals("API 24 gap inserts quantized spacer between 2 children", 3, ll.getChildCount());
        assertEquals("\u2022\u2022\u2022\u2022", ((TextView) ll.getChildAt(0)).getText().toString());
        assertEquals("Public", ((TextView) ll.getChildAt(2)).getText().toString());
    }

    @Test
    @Config(sdk = 34)
    public void progressAndBorderedCardComposeInsideScene() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final PackedSceneBuilder b = new PackedSceneBuilder(5, 1L, 1);
        b.node(2, 1, 0f, 0f, 160f, 60f);
        b.node(3, 2, 0f, 0f, 140f, 12f);

        final PackedTable visual = b.table(NvTables.Visual.KEY, 0, NvTables.Visual.WORDS, true);
        visual.set(2, NvTables.Visual.BACKGROUND, rgba(255, 255, 255, 255));
        visual.set(2, NvTables.Visual.BORDER_COLOR, rgba(200, 200, 200, 255));
        visual.set(2, NvTables.Visual.BORDER_WIDTH, 2f);

        final PackedTable progress = b.table(NvProgressTables.Progress.KEY, 1, NvProgressTables.Progress.WORDS, false);
        progress.set(3, NvProgressTables.Progress.VALUE, 0.6f);
        progress.set(3, NvProgressTables.Progress.TOTAL, 1.0f);

        final SceneReader reader = new SceneReader().attach(b.header(), b.slabs());
        final View root = new WidgetRemoteViewsLowerer()
                .lower(ctx, reader, 12, 1700000000L, null)
                .apply(ctx, new FrameLayout(ctx));
        assertNotNull(findProgressBar(root));
    }

    @Test
    @Config(sdk = 34)
    public void transparentWrappersSkipDepthAndMixedOverlayPlusLinkInflateCleanly() {
        final Context ctx = RuntimeEnvironment.getApplication();
        // 10 transparent single-child wrappers around a Link text node -> collapses without hitting depth cap!
        final PackedSceneBuilder b = new PackedSceneBuilder(16, 1L, 1);
        for (int i = 2; i <= 11; i++) {
            b.node(i, i - 1, 0f, 0f, 100f, 30f);
        }
        final PackedTable text = b.table(NvTables.Text.KEY, 0, NvTables.Text.WORDS, false);
        text.set(11, NvTables.Text.TEXT, "Open Docs");
        final PackedTable link = b.table(NvLinkingTables.Link.KEY, 1, NvLinkingTables.Link.WORDS, false);
        link.set(11, NvLinkingTables.Link.HREF, "https://example.com/docs");

        final SceneReader reader = new SceneReader().attach(b.header(), b.slabs());
        final WidgetRemoteViewsLowerer.LowerResult res = new WidgetRemoteViewsLowerer()
                .lowerWithStats(ctx, reader, 21, 1700000000L, 1700000000_000L, 1000L, false, null);
        assertFalse("Transparent wrappers must collapse without depth capping", res.depthCapped);
        assertTrue("Collapsed depth must stay <= 2", res.maxDepthEmitted <= 2);
        final View root = res.remoteViews.apply(ctx, new FrameLayout(ctx));
        final TextView tv = findFirstText(root);
        assertNotNull(tv);
        assertEquals("Open Docs", tv.getText().toString());
        assertTrue(tv.hasOnClickListeners());
    }

    @Test
    @Config(sdk = 24)
    public void mixedFlowAndAbsoluteCornerBadgeInflateAsOverlayOnApi24() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final PackedSceneBuilder b = new PackedSceneBuilder(6, 1L, 1);
        b.node(2, 1, 0f, 0f, 100f, 20f);
        b.node(3, 1, 0f, 20f, 100f, 20f);
        b.node(4, 1, 80f, 0f, 20f, 20f); // absolute badge

        final PackedTable layout = b.table(NvTables.Layout.KEY, 0, NvTables.Layout.WORDS, true);
        layout.set(1, NvTables.Layout.JUSTIFY_CONTENT, NvTables.Values.JustifyContent.SPACE_BETWEEN);
        layout.set(4, NvTables.Layout.POSITION, NvTables.Values.Position.ABSOLUTE);
        layout.set(4, NvTables.Layout.INSET_RIGHT, lengthPt(4f));

        final PackedTable text = b.table(NvTables.Text.KEY, 1, NvTables.Text.WORDS, false);
        text.set(2, NvTables.Text.TEXT, "Top");
        text.set(3, NvTables.Text.TEXT, "Bottom");
        text.set(4, NvTables.Text.TEXT, "NEW");

        final SceneReader reader = new SceneReader().attach(b.header(), b.slabs());
        final View root = new WidgetRemoteViewsLowerer()
                .lower(ctx, reader, 22, 1700000000L, null)
                .apply(ctx, new FrameLayout(ctx));
        assertTrue("Mixed overlay wraps flow container in FrameLayout", root instanceof FrameLayout);
        final String all = dumpAllText(root);
        assertTrue(all.contains("Top"));
        assertTrue(all.contains("Bottom"));
        assertTrue(all.contains("NEW"));
    }

    @Test
    @Config(sdk = 34)
    public void transparentSlotFixReverseDirectionAndFamilyScopedIntents() {
        final Context ctx = RuntimeEnvironment.getApplication();
        // Background/border with dark override but unset light defaults to transparent (0), NOT black!
        final WidgetAdaptiveColors.ResolvedColor bg = WidgetAdaptiveColors.resolveSlot(
                ctx, NvAdaptivePaintTables.Values.SystemColor.NONE, true, rgba(20, 20, 20, 255), 0, false);
        assertEquals(0x00000000, bg.lightArgb);
        assertEquals(Color.rgb(20, 20, 20), bg.darkArgb);
        // Transparent fixed border (alpha == 0) with no dark override resolves to NONE.
        final WidgetAdaptiveColors.ResolvedColor transBorder = WidgetAdaptiveColors.resolveSlot(
                ctx, NvAdaptivePaintTables.Values.SystemColor.NONE, false, 0, rgba(255, 255, 255, 0), false);
        assertFalse(transBorder.hasColor());

        // ROW_REVERSE reverses flow children and DateText + Gauge lower cleanly with Parcel round-trip.
        final PackedSceneBuilder b = new PackedSceneBuilder(7, 1L, 1);
        b.node(2, 1, 0f, 0f, 60f, 20f);
        b.node(3, 1, 60f, 0f, 60f, 20f);
        b.node(4, 1, 0f, 20f, 60f, 20f);
        b.node(5, 1, 60f, 20f, 60f, 48f);

        final PackedTable layout = b.table(NvTables.Layout.KEY, 0, NvTables.Layout.WORDS, true);
        layout.set(1, NvTables.Layout.FLEX_DIRECTION, NvTables.Values.FlexDirection.ROW_REVERSE);
        final PackedTable text = b.table(NvTables.Text.KEY, 1, NvTables.Text.WORDS, false);
        text.set(2, NvTables.Text.TEXT, "First");
        text.set(3, NvTables.Text.TEXT, "Second");
        final PackedTable dt = b.table(NvDateTextTables.DateText.KEY, 2, NvDateTextTables.DateText.WORDS, false);
        dt.set(4, NvDateTextTables.DateText.TARGET_EPOCH_S, 1700000300L);
        dt.set(4, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.TIMER);
        final PackedTable gauge = b.table(NvGaugeTables.Gauge.KEY, 3, NvGaugeTables.Gauge.WORDS, false);
        gauge.set(5, NvGaugeTables.Gauge.VALUE, 0.5f);
        gauge.set(5, NvGaugeTables.Gauge.MIN, 0f);
        gauge.set(5, NvGaugeTables.Gauge.MAX, 1f);
        gauge.set(5, NvGaugeTables.Gauge.LABEL, "CPU");

        final SceneReader reader = new SceneReader().attach(b.header(), b.slabs());
        final RemoteViews rvSmall = parcelRoundTrip(new WidgetRemoteViewsLowerer()
                .lower(ctx, reader, 88, WidgetTypes.WidgetFamily.SYSTEM_SMALL, 1700000000L, null));
        final View root = rvSmall.apply(ctx, new FrameLayout(ctx));
        final String dumped = dumpAllText(root);
        assertTrue(dumped.indexOf("Second") < dumped.indexOf("First"));
        assertTrue(dumped.contains("CPU"));

        // Family-scoped PendingIntents are distinct across SYSTEM_SMALL vs SYSTEM_MEDIUM.
        assertNotEquals(
                WidgetWireCodec.requestCodeFor(88, WidgetTypes.WidgetFamily.SYSTEM_SMALL, 2, 99L),
                WidgetWireCodec.requestCodeFor(88, WidgetTypes.WidgetFamily.SYSTEM_MEDIUM, 2, 99L));
        assertNotEquals(
                WidgetWireCodec.actionDataUri(88, WidgetTypes.WidgetFamily.SYSTEM_SMALL, 99L, 2),
                WidgetWireCodec.actionDataUri(88, WidgetTypes.WidgetFamily.SYSTEM_MEDIUM, 99L, 2));
    }

    @Test
    @Config(sdk = 34)
    public void buttonInheritsLabelTypographyAndSpaceBetweenHeaderWrapsChildren() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final PackedSceneBuilder b = new PackedSceneBuilder(10, 1L, 1);
        b.node(2, 1, 0f, 0f, 300f, 36f);
        b.node(3, 2, 0f, 0f, 120f, 36f);
        b.node(4, 3, 0f, 0f, 80f, 20f);
        b.node(5, 2, 180f, 0f, 100f, 36f);
        b.node(6, 5, 0f, 0f, 100f, 36f);
        b.node(7, 6, 0f, 0f, 80f, 20f);
        b.node(8, 1, 0f, 40f, 120f, 30f);
        final PackedTable layout = b.table(NvTables.Layout.KEY, 0, NvTables.Layout.WORDS, true);
        layout.set(1, NvTables.Layout.FLEX_DIRECTION, NvTables.Values.FlexDirection.COLUMN);
        layout.set(2, NvTables.Layout.FLEX_DIRECTION, NvTables.Values.FlexDirection.ROW);
        layout.set(2, NvTables.Layout.ALIGN_ITEMS, NvTables.Values.AlignItems.CENTER);
        layout.set(2, NvTables.Layout.JUSTIFY_CONTENT, NvTables.Values.JustifyContent.SPACE_BETWEEN);
        layout.set(3, NvTables.Layout.FLEX_DIRECTION, NvTables.Values.FlexDirection.ROW);
        layout.set(3, NvTables.Layout.ALIGN_ITEMS, NvTables.Values.AlignItems.CENTER);
        layout.set(5, NvTables.Layout.FLEX_DIRECTION, NvTables.Values.FlexDirection.ROW);
        final PackedTable visual = b.table(NvTables.Visual.KEY, 1, NvTables.Visual.WORDS, true);
        visual.set(5, NvTables.Visual.BACKGROUND, 0x3B82F6FF);
        visual.set(5, NvTables.Visual.BORDER_WIDTH, 1f);
        visual.set(5, NvTables.Visual.BORDER_COLOR, 0x3B82F6FF);
        final PackedTable action = b.table(NvWidgetsTables.WidgetAction.KEY, 2, NvWidgetsTables.WidgetAction.WORDS, false);
        action.set(5, NvWidgetsTables.WidgetAction.ACTION_ID, 42L);
        final PackedTable typo = b.table(NvTables.Typography.KEY, 3, NvTables.Typography.WORDS, true);
        typo.set(6, NvTables.Typography.COLOR, 0xFFFFFFFF);
        typo.set(6, NvTables.Typography.TEXT_ALIGN, NvTables.Values.TextAlign.CENTER);
        typo.set(8, NvTables.Typography.FONT_SIZE, 22f);
        final PackedTable text = b.table(NvTables.Text.KEY, 4, NvTables.Text.WORDS, false);
        text.set(4, NvTables.Text.TEXT, "NV Tasks");
        text.set(7, NvTables.Text.TEXT, "+5 min");
        final PackedTable dt = b.table(NvDateTextTables.DateText.KEY, 5, NvDateTextTables.DateText.WORDS, false);
        dt.set(8, NvDateTextTables.DateText.TARGET_EPOCH_S, 1700000300L);
        dt.set(8, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.BOUNDED_COUNTDOWN);
        final SceneReader reader = new SceneReader().attach(b.header(), b.slabs());
        final RemoteViews rv = parcelRoundTrip(new WidgetRemoteViewsLowerer()
                .lower(ctx, reader, 99, WidgetTypes.WidgetFamily.SYSTEM_MEDIUM, 1700000000L, null));
        final View root = rv.apply(ctx, new FrameLayout(ctx));
        final TextView btnText = findTextView(root, "+5 min");
        assertNotNull(btnText);
        assertEquals(0xFFFFFFFF, btnText.getCurrentTextColor());
        final ViewGroup header = (ViewGroup) ((ViewGroup) root).getChildAt(0);
        assertEquals(ViewGroup.LayoutParams.WRAP_CONTENT, header.getChildAt(0).getLayoutParams().width);
        assertEquals(ViewGroup.LayoutParams.WRAP_CONTENT, header.getChildAt(header.getChildCount() - 1).getLayoutParams().width);
    }

    private static TextView findTextView(View v, String expected) {
        if (v instanceof TextView && expected.contentEquals(((TextView) v).getText())) return (TextView) v;
        if (v instanceof ViewGroup) {
            final ViewGroup vg = (ViewGroup) v;
            for (int i = 0; i < vg.getChildCount(); i++) {
                final TextView found = findTextView(vg.getChildAt(i), expected);
                if (found != null) return found;
            }
        }
        return null;
    }

    private static ProgressBar findProgressBar(View v) {
        if (v instanceof ProgressBar) return (ProgressBar) v;
        if (v instanceof ViewGroup) {
            final ViewGroup vg = (ViewGroup) v;
            for (int i = 0; i < vg.getChildCount(); i++) {
                final ProgressBar found = findProgressBar(vg.getChildAt(i));
                if (found != null) return found;
            }
        }
        return null;
    }

    private static String dumpAllText(View v) {
        final StringBuilder sb = new StringBuilder();
        if (v instanceof TextView) sb.append(((TextView) v).getText()).append('|');
        if (v instanceof ViewGroup) {
            final ViewGroup vg = (ViewGroup) v;
            for (int i = 0; i < vg.getChildCount(); i++) {
                sb.append(dumpAllText(vg.getChildAt(i)));
            }
        }
        return sb.toString();
    }
}

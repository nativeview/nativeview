package dev.nve.modules.widgets;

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
import dev.nve.host.PackedSceneBuilder;
import dev.nve.host.PackedTable;
import dev.nve.host.SceneReader;
import dev.nve.linking.generated.NveLinkingTables;
import dev.nve.modules.adaptivepaint.generated.NveAdaptivePaintTables;
import dev.nve.modules.datetext.generated.NveDateTextTables;
import dev.nve.modules.gauge.generated.NveGaugeTables;
import dev.nve.modules.progress.generated.NveProgressTables;
import dev.nve.modules.toggle.generated.NveToggleTables;
import dev.nve.modules.widgets.generated.NveWidgetsTables;
import dev.nve.host.generated.NveTables;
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
        R.layout.nve_w_root_col,
        R.layout.nve_w_root_row,
        R.layout.nve_w_root_frame,
        R.layout.nve_w_root_card,
        R.layout.nve_w_col_start,
        R.layout.nve_w_col_center,
        R.layout.nve_w_col_end,
        R.layout.nve_w_col_wrap_start,
        R.layout.nve_w_col_wrap_center,
        R.layout.nve_w_col_wrap_end,
        R.layout.nve_w_col_weight_start,
        R.layout.nve_w_col_weight_center,
        R.layout.nve_w_col_weight_end,
        R.layout.nve_w_row_start,
        R.layout.nve_w_row_center,
        R.layout.nve_w_row_end,
        R.layout.nve_w_row_wrap_start,
        R.layout.nve_w_row_wrap_center,
        R.layout.nve_w_row_wrap_end,
        R.layout.nve_w_row_weight_start,
        R.layout.nve_w_row_weight_center,
        R.layout.nve_w_row_weight_end,
        R.layout.nve_w_frame_match_w,
        R.layout.nve_w_overlay_col,
        R.layout.nve_w_overlay_row,
        R.layout.nve_w_card_bordered_col,
        R.layout.nve_w_card_bordered_row,
        R.layout.nve_w_card_bordered_frame,
        R.layout.nve_w_badge_top_start,
        R.layout.nve_w_badge_top_end,
        R.layout.nve_w_badge_bottom_start,
        R.layout.nve_w_badge_bottom_end,
        R.layout.nve_w_spacer_h,
        R.layout.nve_w_spacer_v,
        R.layout.nve_w_gap_h_4,
        R.layout.nve_w_gap_h_8,
        R.layout.nve_w_gap_h_12,
        R.layout.nve_w_gap_h_16,
        R.layout.nve_w_gap_v_4,
        R.layout.nve_w_gap_v_8,
        R.layout.nve_w_gap_v_12,
        R.layout.nve_w_gap_v_16,
        R.layout.nve_w_text_start,
        R.layout.nve_w_text_center,
        R.layout.nve_w_text_end,
        R.layout.nve_w_image_fit,
        R.layout.nve_w_image_crop,
        R.layout.nve_w_button_row,
        R.layout.nve_w_button_col,
        R.layout.nve_w_separator_h,
        R.layout.nve_w_separator_v,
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
        final PackedTable visual = b.table(NveTables.Visual.KEY, 0, NveTables.Visual.WORDS, true);
        visual.set(1, NveTables.Visual.BACKGROUND, rgba(20, 40, 60, 255));
        for (int i = 2; i <= 12; i++) {
            b.node(i, i - 1, 0f, 0f, 100f, 40f);
            visual.set(i, NveTables.Visual.BACKGROUND, rgba(20 * i, 40, 60, 255));
        }
        b.node(13, 12, 0f, 0f, 100f, 20f);
        final PackedTable text = b.table(NveTables.Text.KEY, 1, NveTables.Text.WORDS, false);
        text.set(13, NveTables.Text.TEXT, "Too Deep");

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

        final PackedTable toggle = b.table(NveToggleTables.Toggle.KEY, 0, NveToggleTables.Toggle.WORDS, false);
        toggle.set(2, NveToggleTables.Toggle.CHECKED, true);
        toggle.set(2, NveToggleTables.Toggle.DISABLED, false);
        toggle.set(2, NveToggleTables.Toggle.LABEL, "Sync Now");

        final PackedTable action = b.table(NveWidgetsTables.WidgetAction.KEY, 1, NveWidgetsTables.WidgetAction.WORDS, false);
        action.set(2, NveWidgetsTables.WidgetAction.ACTION_ID, 0x11L);
        action.set(2, NveWidgetsTables.WidgetAction.ACTION_SCHEMA_HASH, 0x22L);
        action.set(2, NveWidgetsTables.WidgetAction.ACTION_FLAGS, WidgetTypes.WIDGET_ACTION_TAKES_TOGGLE_BOOL);
        action.set(2, NveWidgetsTables.WidgetAction.ROUTE, "");

        final PackedTable text = b.table(NveTables.Text.KEY, 2, NveTables.Text.WORDS, false);
        text.set(3, NveTables.Text.TEXT, "FALLBACK_MUST_NOT_APPEAR");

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

        final PackedTable text = b.table(NveTables.Text.KEY, 0, NveTables.Text.WORDS, false);
        text.set(2, NveTables.Text.TEXT, "Headline");

        final PackedTable typo = b.table(NveTables.Typography.KEY, 1, NveTables.Typography.WORDS, false);
        typo.set(2, NveTables.Typography.COLOR, rgba(10, 20, 30, 255));
        typo.set(2, NveTables.Typography.FONT_SIZE, 18f);
        typo.set(2, NveTables.Typography.FONT_WEIGHT, 700);
        typo.set(2, NveTables.Typography.MAX_LINES, 2);
        typo.set(2, NveTables.Typography.FONT_STYLE, NveTables.Values.FontStyle.ITALIC);
        typo.set(2, NveTables.Typography.TEXT_ALIGN, NveTables.Values.TextAlign.CENTER);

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

        final PackedTable text = b.table(NveTables.Text.KEY, 0, NveTables.Text.WORDS, false);
        text.set(2, NveTables.Text.TEXT, "Btn A");
        text.set(3, NveTables.Text.TEXT, "Btn B");

        final PackedTable action = b.table(NveWidgetsTables.WidgetAction.KEY, 1, NveWidgetsTables.WidgetAction.WORDS, false);
        action.set(2, NveWidgetsTables.WidgetAction.ACTION_ID, 99L);
        action.set(2, NveWidgetsTables.WidgetAction.ACTION_SCHEMA_HASH, 123L);
        action.set(2, NveWidgetsTables.WidgetAction.ROUTE, "");
        action.set(2, NveWidgetsTables.WidgetAction.PAYLOAD, 1);

        action.set(3, NveWidgetsTables.WidgetAction.ACTION_ID, 99L);
        action.set(3, NveWidgetsTables.WidgetAction.ACTION_SCHEMA_HASH, 123L);
        action.set(3, NveWidgetsTables.WidgetAction.ROUTE, "");
        action.set(3, NveWidgetsTables.WidgetAction.PAYLOAD, 2);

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
                new Intent(ctx, NveWidgetActionReceiver.class)
                        .setAction(NveWidgetActionReceiver.ACTION_WIDGET_DISPATCH)
                        .setData(android.net.Uri.parse(WidgetWireCodec.actionDataUri(100, 99L, 2))),
                PendingIntent.FLAG_NO_CREATE | PendingIntent.FLAG_IMMUTABLE);
        final PendingIntent piNode3 = PendingIntent.getBroadcast(
                ctx,
                WidgetWireCodec.requestCodeFor(100, 3, 99L),
                new Intent(ctx, NveWidgetActionReceiver.class)
                        .setAction(NveWidgetActionReceiver.ACTION_WIDGET_DISPATCH)
                        .setData(android.net.Uri.parse(WidgetWireCodec.actionDataUri(100, 99L, 3))),
                PendingIntent.FLAG_NO_CREATE | PendingIntent.FLAG_IMMUTABLE);
        assertNotNull(piNode2);
        assertNotNull(piNode3);
        assertNotEquals(piNode2, piNode3);
        assertArrayEquals(
                new byte[] {0x0A},
                Shadows.shadowOf(piNode2).getSavedIntent().getByteArrayExtra(NveWidgetActionReceiver.EXTRA_PAYLOAD));
        assertArrayEquals(
                new byte[] {0x0B},
                Shadows.shadowOf(piNode3).getSavedIntent().getByteArrayExtra(NveWidgetActionReceiver.EXTRA_PAYLOAD));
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
                base, NveAdaptivePaintTables.Values.SystemColor.ACCENT, true, darkCustom, lightFixed);
        assertEquals(WidgetAdaptiveColors.Mode.SYSTEM, sys.mode);
        assertNotEquals(sys.lightArgb, sys.darkArgb);

        final WidgetAdaptiveColors.ResolvedColor pair = WidgetAdaptiveColors.resolveSlot(
                base, NveAdaptivePaintTables.Values.SystemColor.NONE, true, darkCustom, lightFixed);
        assertEquals(WidgetAdaptiveColors.Mode.DYNAMIC_PAIR, pair.mode);
        assertEquals(Color.rgb(250, 250, 250), pair.argbFor(WidgetAdaptiveColors.isNightMode(base)));
        assertEquals(Color.rgb(18, 18, 22), pair.argbFor(WidgetAdaptiveColors.isNightMode(nightCtx)));

        final RemoteViews rv = new RemoteViews(nightCtx.getPackageName(), R.layout.nve_w_root_col);
        WidgetAdaptiveColors.applyBackground(nightCtx, rv, R.id.nve_w_container, pair);
        final View view = rv.apply(nightCtx, new FrameLayout(nightCtx));
        assertTrue(view.getBackground() instanceof ColorDrawable);
        assertEquals(Color.rgb(18, 18, 22), ((ColorDrawable) view.getBackground()).getColor());
    }

    @Test
    @Config(sdk = 34)
    public void adaptiveColorsAndResponsiveMapWorkOnApi34() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final WidgetAdaptiveColors.ResolvedColor sys =
                WidgetAdaptiveColors.resolveSystemRole(ctx, NveAdaptivePaintTables.Values.SystemColor.SURFACE_BASE);
        assertEquals(WidgetAdaptiveColors.Mode.SYSTEM, sys.mode);

        final RemoteViews smallRv = new RemoteViews(ctx.getPackageName(), R.layout.nve_w_root_col);
        WidgetAdaptiveColors.applyBackground(ctx, smallRv, R.id.nve_w_container, sys);
        assertNotNull(smallRv.apply(ctx, new FrameLayout(ctx)));

        final RemoteViews medRv = new RemoteViews(ctx.getPackageName(), R.layout.nve_w_root_row);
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

        final PackedTable layout = b.table(NveTables.Layout.KEY, 0, NveTables.Layout.WORDS, true);
        layout.set(1, NveTables.Layout.ROW_GAP, lengthPt(8f));

        final PackedTable text = b.table(NveTables.Text.KEY, 1, NveTables.Text.WORDS, false);
        text.set(2, NveTables.Text.TEXT, "Secret 1234");
        text.set(3, NveTables.Text.TEXT, "Public");

        final PackedTable style = b.table(NveWidgetsTables.WidgetStyle.KEY, 2, NveWidgetsTables.WidgetStyle.WORDS, false);
        style.set(2, NveWidgetsTables.WidgetStyle.STYLE_FLAGS, WidgetTypes.WIDGET_STYLE_PRIVACY_SENSITIVE);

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

        final PackedTable visual = b.table(NveTables.Visual.KEY, 0, NveTables.Visual.WORDS, true);
        visual.set(2, NveTables.Visual.BACKGROUND, rgba(255, 255, 255, 255));
        visual.set(2, NveTables.Visual.BORDER_COLOR, rgba(200, 200, 200, 255));
        visual.set(2, NveTables.Visual.BORDER_WIDTH, 2f);

        final PackedTable progress = b.table(NveProgressTables.Progress.KEY, 1, NveProgressTables.Progress.WORDS, false);
        progress.set(3, NveProgressTables.Progress.VALUE, 0.6f);
        progress.set(3, NveProgressTables.Progress.TOTAL, 1.0f);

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
        final PackedTable text = b.table(NveTables.Text.KEY, 0, NveTables.Text.WORDS, false);
        text.set(11, NveTables.Text.TEXT, "Open Docs");
        final PackedTable link = b.table(NveLinkingTables.Link.KEY, 1, NveLinkingTables.Link.WORDS, false);
        link.set(11, NveLinkingTables.Link.HREF, "https://example.com/docs");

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

        final PackedTable layout = b.table(NveTables.Layout.KEY, 0, NveTables.Layout.WORDS, true);
        layout.set(1, NveTables.Layout.JUSTIFY_CONTENT, NveTables.Values.JustifyContent.SPACE_BETWEEN);
        layout.set(4, NveTables.Layout.POSITION, NveTables.Values.Position.ABSOLUTE);
        layout.set(4, NveTables.Layout.INSET_RIGHT, lengthPt(4f));

        final PackedTable text = b.table(NveTables.Text.KEY, 1, NveTables.Text.WORDS, false);
        text.set(2, NveTables.Text.TEXT, "Top");
        text.set(3, NveTables.Text.TEXT, "Bottom");
        text.set(4, NveTables.Text.TEXT, "NEW");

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
                ctx, NveAdaptivePaintTables.Values.SystemColor.NONE, true, rgba(20, 20, 20, 255), 0, false);
        assertEquals(0x00000000, bg.lightArgb);
        assertEquals(Color.rgb(20, 20, 20), bg.darkArgb);
        // Transparent fixed border (alpha == 0) with no dark override resolves to NONE.
        final WidgetAdaptiveColors.ResolvedColor transBorder = WidgetAdaptiveColors.resolveSlot(
                ctx, NveAdaptivePaintTables.Values.SystemColor.NONE, false, 0, rgba(255, 255, 255, 0), false);
        assertFalse(transBorder.hasColor());

        // ROW_REVERSE reverses flow children and DateText + Gauge lower cleanly with Parcel round-trip.
        final PackedSceneBuilder b = new PackedSceneBuilder(7, 1L, 1);
        b.node(2, 1, 0f, 0f, 60f, 20f);
        b.node(3, 1, 60f, 0f, 60f, 20f);
        b.node(4, 1, 0f, 20f, 60f, 20f);
        b.node(5, 1, 60f, 20f, 60f, 48f);

        final PackedTable layout = b.table(NveTables.Layout.KEY, 0, NveTables.Layout.WORDS, true);
        layout.set(1, NveTables.Layout.FLEX_DIRECTION, NveTables.Values.FlexDirection.ROW_REVERSE);
        final PackedTable text = b.table(NveTables.Text.KEY, 1, NveTables.Text.WORDS, false);
        text.set(2, NveTables.Text.TEXT, "First");
        text.set(3, NveTables.Text.TEXT, "Second");
        final PackedTable dt = b.table(NveDateTextTables.DateText.KEY, 2, NveDateTextTables.DateText.WORDS, false);
        dt.set(4, NveDateTextTables.DateText.TARGET_EPOCH_S, 1700000300L);
        dt.set(4, NveDateTextTables.DateText.MODE, NveDateTextTables.Values.DateTextMode.TIMER);
        final PackedTable gauge = b.table(NveGaugeTables.Gauge.KEY, 3, NveGaugeTables.Gauge.WORDS, false);
        gauge.set(5, NveGaugeTables.Gauge.VALUE, 0.5f);
        gauge.set(5, NveGaugeTables.Gauge.MIN, 0f);
        gauge.set(5, NveGaugeTables.Gauge.MAX, 1f);
        gauge.set(5, NveGaugeTables.Gauge.LABEL, "CPU");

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

package io.github.nativeview.modules.widgets;

import android.app.KeyguardManager;
import android.app.PendingIntent;
import android.content.Context;
import android.os.Build;
import android.os.SystemClock;
import android.util.SizeF;
import android.util.TypedValue;
import android.view.View;
import android.widget.RemoteViews;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.mediafit.generated.NvMediaFitValues;
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables;
import io.github.nativeview.linking.generated.NvLinkingTables;
import io.github.nativeview.modules.image.generated.NvImageTables;
import io.github.nativeview.modules.toggle.generated.NvToggleTables;
import io.github.nativeview.modules.widgets.generated.NvWidgetsTables;
import io.github.nativeview.host.generated.NvTables;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;

/**
 * Zero-lock {@link SceneReader} to pure Android {@link RemoteViews} lowerer.
 *
 * <p>Enforces every verified AOSP {@code RemoteViews} rule: zero AndroidX, zero {@code <Space>},
 * zero non-{@code @RemotableViewMethod} calls, hard {@code MAX_WIDGET_DEPTH = 8} cap, unconditional
 * skipping of {@code nv.toggle} fallback children and transparent single-child wrappers, API 31+
 * fast paths ({@code setViewLayoutMargin}, {@code setColorInt}, {@code setViewOutlinePreferredRadius},
 * {@code RemoteViews(Map<SizeF, RemoteViews>)}), and clean API 24–30 fallbacks.
 */
public final class WidgetRemoteViewsLowerer {
    private final Map<Long, WidgetTableAdapter> adapters;

    /** Result of lowering a scene, exposing emitted depth/node stats for verification. */
    public static final class LowerResult {
        public final RemoteViews remoteViews;
        public final int maxDepthEmitted;
        public final int nodesLowered;
        public final boolean depthCapped;

        LowerResult(RemoteViews remoteViews, int maxDepthEmitted, int nodesLowered, boolean depthCapped) {
            this.remoteViews = remoteViews;
            this.maxDepthEmitted = maxDepthEmitted;
            this.nodesLowered = nodesLowered;
            this.depthCapped = depthCapped;
        }
    }

    /** Creates a lowerer registered with all 5 default Slice 4A module adapters. */
    public WidgetRemoteViewsLowerer() {
        this(WidgetTableAdapter.defaultAdapters());
    }

    /** Creates a lowerer with an immutable snapshot of {@code adapters}. */
    public WidgetRemoteViewsLowerer(Map<Long, WidgetTableAdapter> adapters) {
        this.adapters = adapters == null
                ? Collections.emptyMap()
                : Collections.unmodifiableMap(new HashMap<>(adapters));
    }

    /** Returns the immutable registered adapter map. */
    public Map<Long, WidgetTableAdapter> adapters() {
        return adapters;
    }

    /** Lowers {@code reader} using the device's current wall/elapsed clock and lock screen state. */
    public RemoteViews lower(
            Context context,
            SceneReader reader,
            int appWidgetId,
            long effectiveEpochS,
            WidgetTypes.WidgetResourceLookup resources) {
        return lower(context, reader, appWidgetId, -1, effectiveEpochS, resources);
    }

    /** Family-scoped lowering entry point preventing {@code PendingIntent} collisions across responsive {@code SizeF} variants. */
    public RemoteViews lower(
            Context context,
            SceneReader reader,
            int appWidgetId,
            int family,
            long effectiveEpochS,
            WidgetTypes.WidgetResourceLookup resources) {
        return lowerWithStats(
                context,
                reader,
                appWidgetId,
                family,
                effectiveEpochS,
                System.currentTimeMillis(),
                SystemClock.elapsedRealtime(),
                isKeyguardLocked(context),
                resources).remoteViews;
    }

    /** Deterministic lowering entry point returning {@link LowerResult} stats (ideal for tests). */
    public LowerResult lowerWithStats(
            Context context,
            SceneReader reader,
            int appWidgetId,
            long effectiveEpochS,
            long nowWallMs,
            long nowElapsedMs,
            boolean isDeviceLocked,
            WidgetTypes.WidgetResourceLookup resources) {
        return lowerWithStats(
                context, reader, appWidgetId, -1, effectiveEpochS, nowWallMs, nowElapsedMs, isDeviceLocked, resources);
    }

    /** Family-scoped deterministic lowering entry point returning {@link LowerResult} stats. */
    public LowerResult lowerWithStats(
            Context context,
            SceneReader reader,
            int appWidgetId,
            int family,
            long effectiveEpochS,
            long nowWallMs,
            long nowElapsedMs,
            boolean isDeviceLocked,
            WidgetTypes.WidgetResourceLookup resources) {
        Objects.requireNonNull(context, "context");
        Objects.requireNonNull(reader, "reader");
        final WidgetTypes.WidgetResourceLookup lookup = resources != null ? resources : (id -> null);
        final Session session = new Session(
                context, reader, appWidgetId, family, effectiveEpochS, nowWallMs, nowElapsedMs, isDeviceLocked, lookup);
        final LoweredNode root = session.lowerRoot();
        return new LowerResult(root.rv, session.maxDepthEmitted, session.nodesLowered, session.depthCapped);
    }

    /**
     * Wraps a multi-size {@link RemoteViews} map into API 31+ {@code new RemoteViews(Map<SizeF, RemoteViews>)},
     * falling back cleanly to the largest-area single {@link RemoteViews} on API 24–30.
     */
    public static RemoteViews buildResponsive(Map<SizeF, RemoteViews> sizeMap) {
        return WidgetPrimitiveLowering.buildResponsive(sizeMap);
    }

    static boolean isKeyguardLocked(Context context) {
        if (context == null) return false;
        final KeyguardManager km = (KeyguardManager) context.getSystemService(Context.KEYGUARD_SERVICE);
        return km != null && km.isKeyguardLocked();
    }

    private static final class LoweredNode {
        final RemoteViews rv;
        final int rootViewId;

        LoweredNode(RemoteViews rv, int rootViewId) {
            this.rv = rv;
            this.rootViewId = rootViewId;
        }
    }

    private final class Session implements WidgetTableAdapter.LowerContext {
        final Context context;
        final String pkg;
        final SceneReader reader;
        final int appWidgetId;
        final int family;
        final long effectiveEpochS;
        final long nowWallMs;
        final long nowElapsedMs;
        final float density;
        final boolean isRtl;
        final boolean isDeviceLocked;
        final WidgetTypes.WidgetResourceLookup resources;

        final TableReader layoutTable;
        final TableReader visualTable;
        final TableReader typoTable;
        final TableReader textTable;
        final TableReader imageTable;
        final TableReader linkTable;
        final TableReader a11yTable;
        final TableReader adaptiveTable;
        final TableReader styleTable;
        final TableReader actionTable;
        final TableReader toggleTable;

        int maxDepthEmitted = 0;
        int nodesLowered = 0;
        boolean depthCapped = false;

        Session(
                Context context,
                SceneReader reader,
                int appWidgetId,
                int family,
                long effectiveEpochS,
                long nowWallMs,
                long nowElapsedMs,
                boolean isDeviceLocked,
                WidgetTypes.WidgetResourceLookup resources) {
            this.context = context;
            this.pkg = context.getPackageName();
            this.reader = reader;
            this.appWidgetId = appWidgetId;
            this.family = family;
            this.effectiveEpochS = effectiveEpochS;
            this.nowWallMs = nowWallMs;
            this.nowElapsedMs = nowElapsedMs;
            this.density = context.getResources() != null && context.getResources().getDisplayMetrics() != null
                    ? Math.max(0.5f, context.getResources().getDisplayMetrics().density)
                    : 1f;
            this.isRtl = context.getResources() != null
                    && context.getResources().getConfiguration() != null
                    && context.getResources().getConfiguration().getLayoutDirection() == View.LAYOUT_DIRECTION_RTL;
            this.isDeviceLocked = isDeviceLocked;
            this.resources = resources;

            this.layoutTable = reader.findTable(NvTables.Layout.KEY);
            this.visualTable = reader.findTable(NvTables.Visual.KEY);
            this.typoTable = reader.findTable(NvTables.Typography.KEY);
            this.textTable = reader.findTable(NvTables.Text.KEY);
            this.imageTable = reader.findTable(NvImageTables.Image.KEY);
            this.linkTable = reader.findTable(NvLinkingTables.Link.KEY);
            this.a11yTable = reader.findTable(NvTables.Accessibility.KEY);
            this.adaptiveTable = reader.findTable(NvAdaptivePaintTables.AdaptivePaint.KEY);
            this.styleTable = reader.findTable(NvWidgetsTables.WidgetStyle.KEY);
            this.actionTable = reader.findTable(NvWidgetsTables.WidgetAction.KEY);
            this.toggleTable = reader.findTable(NvToggleTables.Toggle.KEY);
        }

        @Override public Context context() { return context; }
        @Override public int appWidgetId() { return appWidgetId; }
        @Override public long effectiveEpochS() { return effectiveEpochS; }
        @Override public long nowWallMs() { return nowWallMs; }
        @Override public long nowElapsedMs() { return nowElapsedMs; }
        @Override public float density() { return density; }
        @Override public boolean isRtl() { return isRtl; }
        @Override public boolean isDeviceLocked() { return isDeviceLocked; }
        @Override public WidgetTypes.WidgetResourceLookup resources() { return resources; }

        @Override
        public WidgetAdaptiveColors.ResolvedColor resolveTextColor(int nodeIndex) {
            return WidgetAdaptiveColors.resolveForeground(context, reader, typoTable, adaptiveTable, nodeIndex);
        }

        @Override
        public float resolveFontSizeSp(int nodeIndex) {
            final int tRow = typoTable != null ? reader.rowOf(typoTable, nodeIndex) : -1;
            if (tRow < 0) return 0f;
            final float fs = typoTable.f32(tRow, NvTables.Typography.FONT_SIZE);
            return (Float.isFinite(fs) && fs > 0f) ? fs : 0f;
        }

        @Override
        public int layoutDimPx(int nodeIndex, io.github.nativeview.host.FieldSpec field, float defaultDp) {
            final int row = reader.rowOf(layoutTable, nodeIndex);
            final int px = row >= 0 ? dpToPx(layoutTable.u32(row, field)) : 0;
            return px > 0 ? px : Math.max(1, Math.round(defaultDp * density));
        }

        @Override
        public String accessibilityLabel(int nodeIndex) {
            final int row = reader.rowOf(a11yTable, nodeIndex);
            if (row < 0) return null;
            final String label = reader.text(a11yTable, row, NvTables.Accessibility.LABEL);
            return label.isEmpty() ? null : label;
        }

        @Override
        public PendingIntent buildActionPendingIntent(
                int nodeIndex, boolean isCompoundButton, Boolean toggleTargetValue) {
            return WidgetPrimitiveLowering.buildActionPendingIntent(
                    context, reader, actionTable, resources, appWidgetId, family, nodeIndex, isCompoundButton, toggleTargetValue);
        }

        LoweredNode lowerRoot() {
            if (reader.nodeCapacity() > 1 && reader.isLive(1)) {
                final LoweredNode lowered = lowerNode(1, 0, true, false, WidgetPrimitiveLowering.InheritedTypo.NONE);
                if (lowered != null) return lowered;
            }
            return new LoweredNode(new RemoteViews(pkg, R.layout.nv_w_root_col), R.id.nv_w_container);
        }

        private LoweredNode lowerNode(
                int node, int depth, boolean isRoot, boolean parentIsRow, WidgetPrimitiveLowering.InheritedTypo inherited) {
            if (!reader.isLive(node) || isDisplayNone(node)) return null;
            if (depth > WidgetTypes.MAX_WIDGET_DEPTH) {
                depthCapped = true;
                return null;
            }
            if (nodesLowered >= WidgetTypes.MAX_WIDGET_NODES) return null;

            final WidgetPrimitiveLowering.InheritedTypo typo =
                    inherited.merge(context, reader, typoTable, adaptiveTable, node);

            final LoweredNode adapted = tryLowerAdapter(node, depth);
            if (adapted != null) {
                return adapted;
            }

            final List<Integer> visibleChildren = collectVisibleChildren(node);
            if (!isRoot && visibleChildren.size() == 1 && isTransparentWrapper(node)) {
                return lowerNode(visibleChildren.get(0), depth, false, parentIsRow, typo);
            }

            nodesLowered++;
            maxDepthEmitted = Math.max(maxDepthEmitted, depth);

            if (hasTextContent(node)) return lowerText(node, isRoot, typo);
            if (hasImage(node)) return lowerImage(node);
            if (visibleChildren.isEmpty()) {
                if (isSeparator(node)) return lowerSeparator(node, parentIsRow);
                if (isSpacer(node)) {
                    return new LoweredNode(
                            new RemoteViews(pkg, parentIsRow ? R.layout.nv_w_spacer_h : R.layout.nv_w_spacer_v),
                            R.id.nv_w_spacer);
                }
            }
            return lowerContainer(node, visibleChildren, depth, isRoot, parentIsRow, typo);
        }

        private LoweredNode tryLowerAdapter(int node, int depth) {
            if (adapters.isEmpty()) return null;
            WidgetTableAdapter.AdaptedView adapted = null;
            // Prioritize nv.toggle so its fallback children are unconditionally skipped.
            if (toggleTable != null && reader.rowOf(toggleTable, node) >= 0) {
                final WidgetTableAdapter toggleAdapter = adapters.get(NvToggleTables.Toggle.KEY.value());
                if (toggleAdapter != null) {
                    adapted = toggleAdapter.lower(this, reader, toggleTable, node);
                }
            }
            if (adapted == null) {
                final int tableCount = reader.tableCount();
                for (int i = 0; i < tableCount; i++) {
                    final TableReader t = reader.table(i);
                    final WidgetTableAdapter adapter = adapters.get(t.key().value());
                    if (adapter != null && reader.rowOf(t, node) >= 0) {
                        adapted = adapter.lower(this, reader, t, node);
                        if (adapted != null) break;
                    }
                }
            }
            if (adapted == null) return null;
            if (depth + adapted.internalDepth > WidgetTypes.MAX_WIDGET_DEPTH) {
                depthCapped = true;
                return null;
            }
            nodesLowered++;
            maxDepthEmitted = Math.max(maxDepthEmitted, depth + adapted.internalDepth);
            if (adapted.rootViewId != 0) {
                final int styleFlags = widgetStyleFlags(node);
                if (isDeviceLocked && (styleFlags & WidgetTypes.WIDGET_STYLE_PRIVACY_SENSITIVE) != 0) {
                    adapted.remoteViews.setViewVisibility(adapted.rootViewId, View.INVISIBLE);
                } else if (adapted.handlesOwnAction) {
                    applyVisibilityOnly(node, adapted.remoteViews, adapted.rootViewId);
                } else {
                    applyVisibilityAndClick(node, adapted.remoteViews, adapted.rootViewId);
                }
            }
            return new LoweredNode(adapted.remoteViews, adapted.rootViewId);
        }

        private LoweredNode lowerText(int node, boolean isRoot, WidgetPrimitiveLowering.InheritedTypo typo) {
            final int textRow = reader.rowOf(textTable, node);
            String rawText = reader.text(textTable, textRow, NvTables.Text.TEXT);
            if (rawText.isEmpty()) {
                final StringBuilder sb = new StringBuilder();
                collectNestedText(node, sb, 0);
                rawText = sb.toString();
            }
            final int styleFlags = widgetStyleFlags(node);
            final String content = (isDeviceLocked && (styleFlags & WidgetTypes.WIDGET_STYLE_PRIVACY_SENSITIVE) != 0)
                    ? WidgetPrimitiveLowering.REDACTED_PLACEHOLDER
                    : rawText;

            final int tRow = reader.rowOf(typoTable, node);
            final RemoteViews rv = new RemoteViews(pkg, WidgetPrimitiveLowering.chooseTextLayout(typo.textAlign));
            rv.setTextViewText(R.id.nv_w_text, WidgetPrimitiveLowering.applyTextSpans(content, typo));
            WidgetPrimitiveLowering.applyTypographyMetrics(rv, typoTable, tRow, typo.fontSize);

            final WidgetAdaptiveColors.ResolvedColor ownFg = resolveTextColor(node);
            if (ownFg.hasColor()) {
                WidgetAdaptiveColors.applyTextColor(context, rv, R.id.nv_w_text, ownFg);
            } else if ((styleFlags & WidgetTypes.WIDGET_STYLE_ACCENTABLE) != 0) {
                WidgetAdaptiveColors.applyTextColor(
                        context, rv, R.id.nv_w_text,
                        WidgetAdaptiveColors.resolveSystemRole(context, NvAdaptivePaintTables.Values.SystemColor.ACCENT));
            } else if (typo.color.hasColor()) {
                WidgetAdaptiveColors.applyTextColor(context, rv, R.id.nv_w_text, typo.color);
            }

            applyPadding(node, rv, R.id.nv_w_text);
            applyBackgroundAndRadius(node, rv, R.id.nv_w_text, isRoot, styleFlags);
            applyVisibilityAndClick(node, rv, R.id.nv_w_text);
            return new LoweredNode(rv, R.id.nv_w_text);
        }

        private LoweredNode lowerImage(int node) {
            final int iRow = reader.rowOf(imageTable, node);
            final int fit = imageTable.u32(iRow, NvImageTables.Image.FIT);
            final RemoteViews rv = new RemoteViews(
                    pkg, fit == NvMediaFitValues.ImageFit.COVER ? R.layout.nv_w_image_crop : R.layout.nv_w_image_fit);
            final int styleFlags = widgetStyleFlags(node);
            if (isDeviceLocked && (styleFlags & WidgetTypes.WIDGET_STYLE_PRIVACY_SENSITIVE) != 0) {
                rv.setViewVisibility(R.id.nv_w_image, View.INVISIBLE);
                return new LoweredNode(rv, R.id.nv_w_image);
            }
            final String alt = reader.text(imageTable, iRow, NvImageTables.Image.ALT);
            if (!alt.isEmpty()) rv.setContentDescription(R.id.nv_w_image, alt);
            WidgetPrimitiveLowering.bindImageResource(rv, imageTable.u32(iRow, NvImageTables.Image.SRC), resources);
            applyVisibilityAndClick(node, rv, R.id.nv_w_image);
            return new LoweredNode(rv, R.id.nv_w_image);
        }

        private LoweredNode lowerSeparator(int node, boolean parentIsRow) {
            final RemoteViews rv = new RemoteViews(
                    pkg, parentIsRow ? R.layout.nv_w_separator_v : R.layout.nv_w_separator_h);
            final WidgetAdaptiveColors.ResolvedColor bg =
                    WidgetAdaptiveColors.resolveBackground(context, reader, visualTable, adaptiveTable, node);
            WidgetAdaptiveColors.applyBackground(
                    context, rv, R.id.nv_w_separator,
                    bg.hasColor()
                            ? bg
                            : WidgetAdaptiveColors.resolveSystemRole(context, NvAdaptivePaintTables.Values.SystemColor.BORDER_SUBTLE));
            return new LoweredNode(rv, R.id.nv_w_separator);
        }

        private LoweredNode lowerContainer(
                int node,
                List<Integer> children,
                int depth,
                boolean isRoot,
                boolean parentIsRow,
                WidgetPrimitiveLowering.InheritedTypo typo) {
            final int lRow = reader.rowOf(layoutTable, node);
            final int flexDir = lRow >= 0 ? layoutTable.u32(lRow, NvTables.Layout.FLEX_DIRECTION) : 0;
            final boolean isRow = flexDir == NvTables.Values.FlexDirection.ROW
                    || flexDir == NvTables.Values.FlexDirection.ROW_REVERSE;
            final boolean isReverse = flexDir == NvTables.Values.FlexDirection.ROW_REVERSE
                    || flexDir == NvTables.Values.FlexDirection.COLUMN_REVERSE;
            final int justify = lRow >= 0 ? layoutTable.u32(lRow, NvTables.Layout.JUSTIFY_CONTENT) : 0;
            final int alignItems = lRow >= 0 ? layoutTable.u32(lRow, NvTables.Layout.ALIGN_ITEMS) : 0;
            final float flexGrow = lRow >= 0 ? layoutTable.f32(lRow, NvTables.Layout.FLEX_GROW) : 0f;

            final List<Integer> flowChildren = new ArrayList<>(children.size());
            final List<Integer> absChildren = new ArrayList<>(0);
            for (int i = 0; i < children.size(); i++) {
                final int c = children.get(i);
                if (i > 0 && isAbsolutePositioned(c)) absChildren.add(c);
                else flowChildren.add(c);
            }
            if (isReverse && flowChildren.size() > 1) {
                Collections.reverse(flowChildren);
            }
            final boolean pureZStack = !absChildren.isEmpty() && flowChildren.size() == 1;
            final boolean mixedOverlay = !absChildren.isEmpty() && flowChildren.size() > 1;

            final int vRow = reader.rowOf(visualTable, node);
            final float borderWidthDp = vRow >= 0 ? visualTable.f32(vRow, NvTables.Visual.BORDER_WIDTH) : 0f;
            final WidgetAdaptiveColors.ResolvedColor borderColor =
                    WidgetAdaptiveColors.resolveBorder(context, reader, visualTable, adaptiveTable, node);
            final boolean hasBorder = Float.isFinite(borderWidthDp) && borderWidthDp > 0f && borderColor.hasColor();
            final boolean isActionButton = !isRoot && reader.rowOf(actionTable, node) >= 0;
            final int styleFlags = widgetStyleFlags(node);

            final int containerId = R.id.nv_w_container;
            final WidgetPrimitiveLowering.ContainerLayoutChoice choice = WidgetPrimitiveLowering.chooseContainerLayout(
                    mixedOverlay, hasBorder, isActionButton, isRoot, pureZStack, isRow,
                    justify, alignItems, flexGrow > 0f, parentIsRow, layoutTable, lRow);
            final int layoutRes = choice.layoutRes;
            final int outerId = choice.outerId;
            final int extraDepth = choice.extraDepth;

            if (depth + extraDepth - 1 > WidgetTypes.MAX_WIDGET_DEPTH) {
                depthCapped = true;
                return null;
            }
            maxDepthEmitted = Math.max(maxDepthEmitted, depth + extraDepth - 1);

            final RemoteViews rv = new RemoteViews(pkg, layoutRes);
            if (hasBorder) {
                final int borderPx = Math.max(1, Math.round(borderWidthDp * density));
                WidgetAdaptiveColors.applyBackground(context, rv, R.id.nv_w_card_outer, borderColor);
                rv.setViewPadding(R.id.nv_w_card_outer, borderPx, borderPx, borderPx, borderPx);
                applyOutlineRadius(node, rv, R.id.nv_w_card_outer, isRoot, styleFlags);
            }

            applyPadding(node, rv, containerId);
            applyBackgroundAndRadius(node, rv, containerId, isRoot && !hasBorder, styleFlags);
            applyVisibilityAndClick(node, rv, outerId);

            if (isDeviceLocked && (styleFlags & WidgetTypes.WIDGET_STYLE_PRIVACY_SENSITIVE) != 0) {
                rv.setViewVisibility(containerId, View.INVISIBLE);
                return new LoweredNode(rv, outerId);
            }

            final int childDepth = depth + extraDepth;
            if (childDepth > WidgetTypes.MAX_WIDGET_DEPTH) {
                if (!children.isEmpty()) depthCapped = true;
                return new LoweredNode(rv, outerId);
            }

            final float gapDp = resolveGapDp(lRow, isRow);
            final boolean spaceBetween = justify == NvTables.Values.JustifyContent.SPACE_BETWEEN
                    || justify == NvTables.Values.JustifyContent.SPACE_AROUND
                    || justify == NvTables.Values.JustifyContent.SPACE_EVENLY;

            if (pureZStack) {
                final LoweredNode baseChild = lowerNode(flowChildren.get(0), childDepth, false, false, typo);
                if (baseChild != null) rv.addView(containerId, baseChild.rv);
                addOverlayBadges(rv, containerId, absChildren, childDepth, typo);
            } else {
                int addedFlow = 0;
                for (int c : flowChildren) {
                    final LoweredNode child = lowerNode(c, childDepth, false, isRow, typo);
                    if (child == null) continue;
                    if (addedFlow > 0) {
                        if (spaceBetween) {
                            rv.addView(containerId, new RemoteViews(
                                    pkg, isRow ? R.layout.nv_w_spacer_h : R.layout.nv_w_spacer_v));
                        } else if (gapDp > 0f) {
                            applyChildGap(rv, containerId, child, isRow, gapDp);
                        }
                    }
                    rv.addView(containerId, child.rv);
                    addedFlow++;
                }
                if (mixedOverlay) {
                    addOverlayBadges(rv, R.id.nv_w_overlay_root, absChildren, depth + 1, typo);
                }
            }
            return new LoweredNode(rv, outerId);
        }

        private void addOverlayBadges(
                RemoteViews parentRv,
                int frameId,
                List<Integer> absChildren,
                int badgeDepth,
                WidgetPrimitiveLowering.InheritedTypo typo) {
            if (badgeDepth + 1 > WidgetTypes.MAX_WIDGET_DEPTH) {
                depthCapped = true;
                return;
            }
            for (int absNode : absChildren) {
                final LoweredNode lowered = lowerNode(absNode, badgeDepth + 1, false, false, typo);
                if (lowered == null) continue;
                final int cornerLayout = WidgetPrimitiveLowering.chooseBadgeCornerLayout(
                        layoutTable, reader.rowOf(layoutTable, absNode));
                final RemoteViews badgeSlot = new RemoteViews(pkg, cornerLayout);
                badgeSlot.addView(R.id.nv_w_container, lowered.rv);
                parentRv.addView(frameId, badgeSlot);
            }
        }

        private void applyChildGap(
                RemoteViews parentRv, int containerId, LoweredNode child, boolean isRow, float gapDp) {
            if (Build.VERSION.SDK_INT >= 31 && child.rootViewId != 0) {
                final int marginType = isRow ? RemoteViews.MARGIN_START : RemoteViews.MARGIN_TOP;
                child.rv.setViewLayoutMargin(child.rootViewId, marginType, gapDp, TypedValue.COMPLEX_UNIT_DIP);
            } else {
                parentRv.addView(containerId, new RemoteViews(
                        pkg, WidgetPrimitiveLowering.quantizedGapLayout(isRow, gapDp)));
            }
        }

        private float resolveGapDp(int lRow, boolean isRow) {
            return WidgetPrimitiveLowering.resolveGapDp(layoutTable, lRow, isRow);
        }

        private void applyPadding(int node, RemoteViews rv, int viewId) {
            WidgetPrimitiveLowering.applyPadding(reader, layoutTable, node, rv, viewId, density);
        }

        private int dpToPx(int lengthWord) {
            return WidgetPrimitiveLowering.dpToPx(lengthWord, density);
        }

        private void applyBackgroundAndRadius(
                int node, RemoteViews rv, int viewId, boolean isRoot, int styleFlags) {
            final WidgetAdaptiveColors.ResolvedColor bg =
                    WidgetAdaptiveColors.resolveBackground(context, reader, visualTable, adaptiveTable, node);
            if (bg.hasColor()) WidgetAdaptiveColors.applyBackground(context, rv, viewId, bg);
            applyOutlineRadius(node, rv, viewId, isRoot, styleFlags);
        }

        private void applyOutlineRadius(int node, RemoteViews rv, int viewId, boolean isRoot, int styleFlags) {
            WidgetPrimitiveLowering.applyOutlineRadius(reader, visualTable, node, rv, viewId, isRoot, styleFlags);
        }

        private void applyVisibilityOnly(int node, RemoteViews rv, int viewId) {
            final int vRow = reader.rowOf(visualTable, node);
            if (vRow >= 0 && visualTable.u32(vRow, NvTables.Visual.VISIBILITY) == NvTables.Values.Visibility.HIDDEN) {
                rv.setViewVisibility(viewId, View.INVISIBLE);
            }
        }

        private void applyVisibilityAndClick(int node, RemoteViews rv, int viewId) {
            applyVisibilityOnly(node, rv, viewId);
            if (reader.rowOf(actionTable, node) >= 0) {
                final PendingIntent pi = buildActionPendingIntent(node, false, null);
                if (pi != null) rv.setOnClickPendingIntent(viewId, pi);
                return;
            }
            final int linkRow = reader.rowOf(linkTable, node);
            if (linkRow >= 0) {
                final PendingIntent pi = WidgetPrimitiveLowering.buildLinkPendingIntent(
                        context, appWidgetId, family, node, reader.text(linkTable, linkRow, NvLinkingTables.Link.HREF));
                if (pi != null) rv.setOnClickPendingIntent(viewId, pi);
            }
        }

        private void collectNestedText(int node, StringBuilder out, int depth) {
            if (depth >= 8) return;
            for (int child : collectVisibleChildren(node)) {
                final int r = reader.rowOf(textTable, child);
                if (r >= 0) {
                    final String s = reader.text(textTable, r, NvTables.Text.TEXT);
                    if (!s.isEmpty()) out.append(s);
                }
                collectNestedText(child, out, depth + 1);
            }
        }

        private List<Integer> collectVisibleChildren(int node) {
            return WidgetPrimitiveLowering.collectVisibleChildren(reader, layoutTable, node);
        }

        private boolean isDisplayNone(int node) { return WidgetPrimitiveLowering.isDisplayNone(reader, layoutTable, node); }
        private boolean isAbsolutePositioned(int node) { return WidgetPrimitiveLowering.isAbsolutePositioned(reader, layoutTable, node); }
        private boolean hasTextContent(int node) { return textTable != null && reader.rowOf(textTable, node) >= 0; }
        private boolean hasImage(int node) { return imageTable != null && reader.rowOf(imageTable, node) >= 0; }
        private boolean isSeparator(int node) { return WidgetPrimitiveLowering.isSeparator(reader, a11yTable, node); }
        private boolean isSpacer(int node) { return WidgetPrimitiveLowering.isSpacer(context, reader, layoutTable, visualTable, adaptiveTable, node); }

        private boolean isTransparentWrapper(int node) {
            return WidgetPrimitiveLowering.isTransparentWrapper(
                    context, reader, layoutTable, visualTable, textTable, imageTable,
                    actionTable, linkTable, adaptiveTable, widgetStyleFlags(node), density, node);
        }

        private int widgetStyleFlags(int node) {
            final int row = reader.rowOf(styleTable, node);
            return row >= 0 ? styleTable.u32(row, NvWidgetsTables.WidgetStyle.STYLE_FLAGS) : 0;
        }
    }
}

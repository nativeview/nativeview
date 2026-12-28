package io.github.nativeview.android.internal;

import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.Button;
import android.widget.CheckBox;
import android.widget.ImageView;
import android.widget.ProgressBar;
import android.widget.RadioButton;
import android.widget.SeekBar;
import android.widget.Switch;

import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.SceneAccName;
import io.github.nativeview.host.SceneListSemantics;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.SceneSemantics.Tables;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvTables;

import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/** TalkBack accessibility semantics and bidirectional screen-reader actions for Android Views. */
public final class NvViewA11y {
    private static final ThreadLocal<SceneAccName.Scratch> ACC_SCRATCH =
            ThreadLocal.withInitial(SceneAccName.Scratch::new);

    private NvViewA11y() {}

    /** Reusable per-view {@link View.AccessibilityDelegate}, refreshed in place each frame. */
    public static final class Delegate extends View.AccessibilityDelegate {
        int nodeId;
        FrameHost surface;
        float widthDp;
        float heightDp;
        boolean pressable;
        boolean focusable;
        boolean nativeWidget;
        int role = -1;
        int checked = -1;
        int current = -1;
        int expanded = -1;
        int live = -1;
        float valueMin = Float.NaN;
        float valueMax = Float.NaN;
        float valueNow = Float.NaN;
        boolean required = false;
        int posInSet = 0;
        int setSize = 0;
        int listItemCount = 0;
        String hint = "";
        String keyShortcuts = "";
        String valueText = "";

        private static String combineHintAndShortcuts(String hint, String keyShortcuts) {
            if (keyShortcuts.isEmpty()) return hint;
            if (hint.isEmpty()) return "Shortcut: " + keyShortcuts;
            return hint + ", Shortcut: " + keyShortcuts;
        }

        @Override
        public void onInitializeAccessibilityNodeInfo(View host, AccessibilityNodeInfo info) {
            super.onInitializeAccessibilityNodeInfo(host, info);
            final String cls = className(role);
            if (cls != null) info.setClassName(cls);
            final boolean enabled = !NvViewStyle.isSubtreeDisabled(host, null);
            info.setEnabled(enabled);
            if (checked >= 0) { info.setCheckable(true); setChecked(info, checked); }
            if (required) setFieldRequired(info, true);
            if (Build.VERSION.SDK_INT >= 28 && role == NvTables.Values.AriaRole.HEADING) info.setHeading(true);
            if (role == NvTables.Values.AriaRole.LIST && listItemCount > 0) {
                info.setCollectionInfo(collectionInfo(listItemCount));
            }
            if (role == NvTables.Values.AriaRole.LIST_ITEM && posInSet > 0) {
                info.setCollectionItemInfo(collectionItemInfo(posInSet - 1));
            }
            if (Build.VERSION.SDK_INT >= 26) {
                String baseHint = hint;
                if (nativeWidget && baseHint.isEmpty() && !keyShortcuts.isEmpty()) {
                    final CharSequence existing = info.getHintText();
                    if (existing != null) baseHint = existing.toString();
                }
                final String combinedHint = combineHintAndShortcuts(baseHint, keyShortcuts);
                if (!combinedHint.isEmpty()) info.setHintText(combinedHint);
            }
            if (!keyShortcuts.isEmpty()) {
                info.getExtras().putCharSequence("nv.aria.keyshortcuts", keyShortcuts);
            }
            if (Build.VERSION.SDK_INT >= 30) {
                final String sd = SceneSemantics.stateDescription(valueText, current, expanded);
                if (!sd.isEmpty()) info.setStateDescription(sd);
            }
            final boolean hasRange = Float.isFinite(valueMin) && Float.isFinite(valueMax)
                    && Float.isFinite(valueNow) && valueMax >= valueMin;
            if (hasRange) info.setRangeInfo(rangeInfo(valueMin, valueMax, valueNow));
            if (enabled) {
                if (pressable) {
                    info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_CLICK);
                    if (expanded == NvTables.Values.AriaTriState.FALSE) {
                        info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_EXPAND);
                    } else if (expanded == NvTables.Values.AriaTriState.TRUE
                            || expanded == NvTables.Values.AriaTriState.MIXED) {
                        info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_COLLAPSE);
                    }
                }
                info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_LONG_CLICK);
                if (focusable) info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_FOCUS);
                if (role == NvTables.Values.AriaRole.SLIDER) {
                    if (Build.VERSION.SDK_INT >= 24 && hasRange) {
                        info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_PROGRESS);
                    }
                    info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_FORWARD);
                    info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_BACKWARD);
                }
            }
        }

        @Override
        public boolean performAccessibilityAction(View host, int action, Bundle args) {
            final boolean isSetProgress = Build.VERSION.SDK_INT >= 24
                    && action == AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_PROGRESS.getId();
            final boolean isSliderStep = role == NvTables.Values.AriaRole.SLIDER
                    && (action == AccessibilityNodeInfo.ACTION_SCROLL_FORWARD
                        || action == AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD);
            final boolean isExpandCollapse = action == AccessibilityNodeInfo.ACTION_EXPAND
                    || action == AccessibilityNodeInfo.ACTION_COLLAPSE;
            final boolean isInteractive = action == AccessibilityNodeInfo.ACTION_CLICK
                    || action == AccessibilityNodeInfo.ACTION_LONG_CLICK
                    || action == AccessibilityNodeInfo.ACTION_FOCUS
                    || isExpandCollapse
                    || isSetProgress
                    || isSliderStep;
            if (!isInteractive) {
                return super.performAccessibilityAction(host, action, args);
            }
            if (surface == null || nodeId == 0 || NvViewStyle.isSubtreeDisabled(host, null)) {
                return false;
            }
            if (nativeWidget) {
                if (action == AccessibilityNodeInfo.ACTION_LONG_CLICK && !host.isLongClickable()) {
                    surface.send(r -> r.contextMenu(nodeId, System.nanoTime() / 1000L, widthDp * 0.5f, heightDp * 0.5f));
                    return true;
                }
                if (action == AccessibilityNodeInfo.ACTION_FOCUS) {
                    if (!host.isFocusable()) return false;
                    return host.hasFocus() || host.requestFocus() || host.requestFocusFromTouch();
                }
                return super.performAccessibilityAction(host, action, args);
            }
            if (action == AccessibilityNodeInfo.ACTION_CLICK) {
                if (!pressable) return false;
                surface.send(r -> r.press(nodeId, System.nanoTime() / 1000L, widthDp * 0.5f, heightDp * 0.5f));
                return true;
            }
            if (action == AccessibilityNodeInfo.ACTION_EXPAND) {
                if (!pressable || expanded != NvTables.Values.AriaTriState.FALSE) return false;
                surface.send(r -> r.press(nodeId, System.nanoTime() / 1000L, widthDp * 0.5f, heightDp * 0.5f));
                return true;
            }
            if (action == AccessibilityNodeInfo.ACTION_COLLAPSE) {
                if (!pressable || (expanded != NvTables.Values.AriaTriState.TRUE
                        && expanded != NvTables.Values.AriaTriState.MIXED)) return false;
                surface.send(r -> r.press(nodeId, System.nanoTime() / 1000L, widthDp * 0.5f, heightDp * 0.5f));
                return true;
            }
            if (action == AccessibilityNodeInfo.ACTION_LONG_CLICK) {
                surface.send(r -> r.contextMenu(nodeId, System.nanoTime() / 1000L, widthDp * 0.5f, heightDp * 0.5f));
                return true;
            }
            if (action == AccessibilityNodeInfo.ACTION_FOCUS) {
                if (!focusable) return false;
                return host.hasFocus() || host.requestFocus() || host.requestFocusFromTouch();
            }
            if (isSetProgress
                    && args != null
                    && args.containsKey(AccessibilityNodeInfo.ACTION_ARGUMENT_PROGRESS_VALUE)) {
                final float v = args.getFloat(AccessibilityNodeInfo.ACTION_ARGUMENT_PROGRESS_VALUE, Float.NaN);
                if (!Float.isFinite(v)) return false;
                final byte[] payload = ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putDouble(v).array();
                surface.send(r -> r.custom(nodeId, System.nanoTime() / 1000L, "setnumericvalue", payload, NvAbi.EVENT_FLAG_NO_BUBBLE));
                return true;
            }
            if (isSliderStep) {
                final String key = action == AccessibilityNodeInfo.ACTION_SCROLL_FORWARD ? "ArrowRight" : "ArrowLeft";
                surface.send(r -> {
                    final long ts = System.nanoTime() / 1000L;
                    r.keyDown(nodeId, ts, key, key, 0, 0);
                    r.keyUp(nodeId, ts, key, key, 0, 0);
                });
                return true;
            }
            return super.performAccessibilityAction(host, action, args);
        }
    }

    // API 36 AccessibilityNodeInfo.setChecked(int) (FALSE=0, TRUE=1, PARTIAL=2); reflective for compileSdk 35.
    private static final Method A11Y_SET_CHECKED_INT = findSetCheckedInt();
    // API 36 AccessibilityNodeInfo.setFieldRequired(boolean); reflective for compileSdk 35.
    private static final Method A11Y_SET_FIELD_REQUIRED = findSetFieldRequired();
    private static Method findSetCheckedInt() {
        if (Build.VERSION.SDK_INT < 36) return null;
        try { return AccessibilityNodeInfo.class.getMethod("setChecked", int.class); }
        catch (NoSuchMethodException ignored) { return null; }
    }
    private static Method findSetFieldRequired() {
        if (Build.VERSION.SDK_INT < 36) return null;
        try { return AccessibilityNodeInfo.class.getMethod("setFieldRequired", boolean.class); }
        catch (NoSuchMethodException ignored) { return null; }
    }

    private static void setFieldRequired(AccessibilityNodeInfo info, boolean required) {
        if (A11Y_SET_FIELD_REQUIRED != null) {
            try { A11Y_SET_FIELD_REQUIRED.invoke(info, required); } catch (ReflectiveOperationException ignored) {}
        }
    }

    @SuppressWarnings("deprecation")
    public static AccessibilityNodeInfo.RangeInfo rangeInfo(float min, float max, float now) {
        if (Build.VERSION.SDK_INT >= 30) {
            return new AccessibilityNodeInfo.RangeInfo(AccessibilityNodeInfo.RangeInfo.RANGE_TYPE_FLOAT, min, max, now);
        }
        return AccessibilityNodeInfo.RangeInfo.obtain(AccessibilityNodeInfo.RangeInfo.RANGE_TYPE_FLOAT, min, max, now);
    }

    @SuppressWarnings("deprecation")
    private static AccessibilityNodeInfo.CollectionInfo collectionInfo(int itemCount) {
        if (Build.VERSION.SDK_INT >= 30) {
            return new AccessibilityNodeInfo.CollectionInfo(itemCount, 1, false);
        }
        return AccessibilityNodeInfo.CollectionInfo.obtain(itemCount, 1, false);
    }

    @SuppressWarnings("deprecation")
    private static AccessibilityNodeInfo.CollectionItemInfo collectionItemInfo(int rowIndex) {
        if (Build.VERSION.SDK_INT >= 30) {
            return new AccessibilityNodeInfo.CollectionItemInfo(rowIndex, 1, 0, 1, false);
        }
        return AccessibilityNodeInfo.CollectionItemInfo.obtain(rowIndex, 1, 0, 1, false);
    }

    @SuppressWarnings("deprecation")
    private static void setChecked(AccessibilityNodeInfo info, int checked) {
        if (A11Y_SET_CHECKED_INT != null) {
            int s = checked == NvTables.Values.AriaTriState.TRUE ? 1 : checked == NvTables.Values.AriaTriState.MIXED ? 2 : 0;
            try { A11Y_SET_CHECKED_INT.invoke(info, s); return; } catch (ReflectiveOperationException ignored) {}
        }
        info.setChecked(checked == NvTables.Values.AriaTriState.TRUE);
    }

    /** Refreshes TalkBack semantics and action bindings on {@code view}. */
    public static void apply(
            View view, NvViewStyle.ViewState st, Tables t, SceneReader s, int index, int nodeId,
            FrameHost surface, boolean interactive, boolean focusable, boolean preserveDefaultLabel) {
        final int row = s.rowOf(t.accessibility, index);
        final int idRow = s.rowOf(t.debugId, index);
        view.setTag(idRow < 0 ? null : s.text(t.debugId, idRow, NvTables.DebugId.TEST_ID));
        view.setEnabled(!SceneSemantics.ownDisabled(s, t, index));
        final Delegate d = st.a11y;
        d.nodeId = nodeId;
        d.surface = surface;
        d.widthDp = Math.max(0f, SceneSemantics.finite(s.width(index), 0f));
        d.heightDp = Math.max(0f, SceneSemantics.finite(s.height(index), 0f));
        d.pressable = interactive;
        d.focusable = focusable;
        d.nativeWidget = preserveDefaultLabel;
        final boolean dispNone = SceneSemantics.displayNone(s, index);
        final boolean visHidden = !dispNone && SceneSemantics.effectiveVisibilityHidden(s, t, index);
        final boolean ancestorHidden = SceneSemantics.hasHiddenA11yAncestor(s, t, index)
                || SceneAccName.inert(s, t, index);
        if (row < 0) {
            if (!preserveDefaultLabel || st.hasA11yLabel) { view.setContentDescription(null); st.hasA11yLabel = false; }
            d.role = -1; d.checked = -1; d.current = -1; d.expanded = -1; d.live = -1;
            d.valueMin = Float.NaN; d.valueMax = Float.NaN; d.valueNow = Float.NaN;
            d.required = false;
            d.posInSet = 0; d.setSize = 0; d.listItemCount = 0;
            d.hint = ""; d.keyShortcuts = ""; d.valueText = "";
            view.setSelected(false);
            view.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_NONE);
            if (dispNone || visHidden || ancestorHidden) {
                view.setAccessibilityDelegate(null);
                view.setImportantForAccessibility((dispNone || ancestorHidden)
                        ? View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
                        : View.IMPORTANT_FOR_ACCESSIBILITY_NO);
                return;
            }
            view.setAccessibilityDelegate((interactive || focusable) ? d : null);
            view.setImportantForAccessibility(interactive ? View.IMPORTANT_FOR_ACCESSIBILITY_YES : View.IMPORTANT_FOR_ACCESSIBILITY_AUTO);
            return;
        }
        final TableReader a = t.accessibility;
        final boolean subtreeHidden = a.bool(row, NvTables.Accessibility.HIDDEN)
                || a.bool(row, NvTables.Accessibility.UNTIL_FOUND) || dispNone || ancestorHidden;
        final boolean presentation = SceneSemantics.isEffectivePresentation(s, t, index, row);
        final int rawRole = a.u32Or(row, NvTables.Accessibility.ROLE, -1);
        d.role = (rawRole == NvTables.Values.AriaRole.PRESENTATION && !presentation) ? -1 : rawRole;
        if (subtreeHidden || visHidden || presentation) {
            if (!preserveDefaultLabel || st.hasA11yLabel) { view.setContentDescription(null); st.hasA11yLabel = false; }
            d.checked = -1; d.current = -1; d.expanded = -1; d.live = -1;
            d.valueMin = Float.NaN; d.valueMax = Float.NaN; d.valueNow = Float.NaN;
            d.required = false;
            d.posInSet = 0; d.setSize = 0; d.listItemCount = 0;
            d.hint = ""; d.keyShortcuts = ""; d.valueText = "";
            view.setSelected(false);
            view.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_NONE);
            view.setAccessibilityDelegate(null);
            view.setImportantForAccessibility(subtreeHidden
                    ? View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
                    : View.IMPORTANT_FOR_ACCESSIBILITY_NO);
            return;
        }
        final String label = SceneAccName.computeAccessibleName(
                s, t, surface, index, ACC_SCRATCH.get(), !preserveDefaultLabel);
        d.hint = s.text(a, row, NvTables.Accessibility.HINT);
        d.keyShortcuts = s.text(a, row, NvTables.Accessibility.KEY_SHORTCUTS);
        d.valueText = s.text(a, row, NvTables.Accessibility.VALUE_TEXT);
        d.checked = a.u32Or(row, NvTables.Accessibility.CHECKED, -1);
        d.current = a.u32Or(row, NvTables.Accessibility.CURRENT, -1);
        d.expanded = a.u32Or(row, NvTables.Accessibility.EXPANDED, -1);
        d.live = a.u32Or(row, NvTables.Accessibility.LIVE, -1);
        d.valueMin = a.isPresent(row, NvTables.Accessibility.VALUE_MIN) ? a.f32(row, NvTables.Accessibility.VALUE_MIN) : Float.NaN;
        d.valueMax = a.isPresent(row, NvTables.Accessibility.VALUE_MAX) ? a.f32(row, NvTables.Accessibility.VALUE_MAX) : Float.NaN;
        d.valueNow = a.isPresent(row, NvTables.Accessibility.VALUE_NOW) ? a.f32(row, NvTables.Accessibility.VALUE_NOW) : Float.NaN;
        d.required = a.bool(row, NvTables.Accessibility.REQUIRED);
        if (d.role == NvTables.Values.AriaRole.LIST_ITEM) {
            final long lp = SceneListSemantics.listItemSetPosition(s, a, index);
            d.posInSet = SceneListSemantics.unpackPosInSet(lp);
            d.setSize = SceneListSemantics.unpackSetSize(lp);
            d.listItemCount = 0;
        } else if (d.role == NvTables.Values.AriaRole.LIST) {
            d.posInSet = 0; d.setSize = 0;
            d.listItemCount = SceneListSemantics.listItemCount(s, a, index);
        } else {
            d.posInSet = 0; d.setSize = 0; d.listItemCount = 0;
        }
        final int liveMode = d.live == NvTables.Values.AriaLive.ASSERTIVE
                ? View.ACCESSIBILITY_LIVE_REGION_ASSERTIVE
                : d.live == NvTables.Values.AriaLive.POLITE
                    ? View.ACCESSIBILITY_LIVE_REGION_POLITE
                    : View.ACCESSIBILITY_LIVE_REGION_NONE;
        view.setAccessibilityLiveRegion(liveMode);
        if (!label.isEmpty()) {
            view.setContentDescription(label);
            st.hasA11yLabel = true;
        } else if (!preserveDefaultLabel || st.hasA11yLabel) {
            view.setContentDescription(null);
            st.hasA11yLabel = false;
        }
        view.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_YES);
        view.setSelected(a.u32Or(row, NvTables.Accessibility.SELECTED, -1) == NvTables.Values.AriaTriState.TRUE
                || d.current >= 0);
        view.setAccessibilityDelegate(d);
    }

    private static String className(int role) {
        switch (role) {
            case NvTables.Values.AriaRole.BUTTON:
            case NvTables.Values.AriaRole.LINK: return Button.class.getName();
            case NvTables.Values.AriaRole.CHECKBOX: return CheckBox.class.getName();
            case NvTables.Values.AriaRole.SWITCH: return Switch.class.getName();
            case NvTables.Values.AriaRole.RADIO: return RadioButton.class.getName();
            case NvTables.Values.AriaRole.SLIDER: return SeekBar.class.getName();
            case NvTables.Values.AriaRole.PROGRESS_BAR: return ProgressBar.class.getName();
            case NvTables.Values.AriaRole.IMAGE: return ImageView.class.getName();
            default: return null;
        }
    }
}

package io.github.nativeview.compose

import io.github.nativeview.host.BoxShapeNative
import io.github.nativeview.host.FontSettings
import io.github.nativeview.host.ParagraphSlabs
import io.github.nativeview.host.SceneAccName
import io.github.nativeview.host.SceneListSemantics
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.TextRes
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables

internal fun captureTextStyle(
    s: SceneReader,
    t: SceneSemantics.Tables,
    i: Int,
    st: SceneSemantics.TextStyle,
    resources: NvResourceLookup,
    prev: NvTextStyle?,
    reusable: (Int) -> Boolean,
): NvTextStyle {
    st.resolve(s, t, i)
    val baseDir = if (s.facts().layoutDirectionAt(i) == NvRuntimeAbi.LAYOUT_DIR_RTL) {
        NvRuntimeAbi.BASE_DIR_RTL
    } else {
        NvRuntimeAbi.BASE_DIR_LTR
    }
    fun settings(resId: Int, features: Boolean, prevId: Int?, prevValue: FontSettings?): FontSettings? = when {
        resId == 0 -> null
        prevId == resId && reusable(resId) -> prevValue
        else -> captureDecodeFontSettings(resId, features, resources)
    }
    val fontFamily = when {
        st.fontFamily == 0 -> ""
        prev?.fontFamilyResId == st.fontFamily && reusable(st.fontFamily) -> prev.fontFamily
        else -> captureDecodeTextRes(st.fontFamily, resources)
    }
    return NvTextStyle(
        color = st.color, fontSize = st.fontSize, fontWeight = st.fontWeight, italic = st.italic,
        align = st.align, baseDirection = baseDir, fontFamily = fontFamily, fontFamilyResId = st.fontFamily,
        userSelect = st.userSelect, letterSpacing = st.letterSpacing,
        fontVariations = settings(st.fontVariations, false, prev?.fontVariationsResId, prev?.fontVariations),
        fontVariationsResId = st.fontVariations,
        fontFeatures = settings(st.fontFeatures, true, prev?.fontFeaturesResId, prev?.fontFeatures),
        fontFeaturesResId = st.fontFeatures,
        decoration = st.textDecoration,
        decorationStyle = st.textDecorationStyle,
    )
}

internal fun captureDecodeTextRes(resId: Int, resources: NvResourceLookup): String =
    if (resId == 0) {
        ""
    } else {
        resources.resource(resId)
            ?.takeIf { it.kind == TextRes.KIND }
            ?.let { TextRes.decode(it.bytes) }
            ?: ""
    }

internal fun captureDecodeFontSettings(resId: Int, features: Boolean, resources: NvResourceLookup): FontSettings? =
    if (resId == 0) {
        null
    } else {
        resources.resource(resId)
            ?.takeIf { it.kind == (if (features) FontSettings.FEATURES_KIND else FontSettings.VARIATIONS_KIND) }
            ?.let { FontSettings.decode(it.bytes, features) }
            ?.takeIf { !it.isEmpty() }
    }

internal fun captureSemantics(
    s: SceneReader,
    t: SceneSemantics.Tables,
    i: Int,
    disabled: Boolean,
    resources: NvResourceLookup = NvResourceLookup.EMPTY,
    accScratch: SceneAccName.Scratch? = null,
    isTextNode: Boolean = false,
    isNativeComponent: Boolean = false,
    setSem: io.github.nativeview.host.TableReader? = null,
): NvSemantics {
    val testRow = s.rowOf(t.debugId, i)
    val testId = if (testRow >= 0) s.text(t.debugId, testRow, NvTables.DebugId.TEST_ID) else ""
    val hiddenStyle = SceneSemantics.displayNone(s, i) ||
        SceneSemantics.effectiveVisibilityHidden(s, t, i) ||
        SceneSemantics.hasHiddenA11yAncestor(s, t, i) ||
        SceneAccName.inert(s, t, i)
    val r = s.rowOf(t.accessibility, i)
    if (r < 0) return NvSemantics(testId = testId, hidden = hiddenStyle, disabled = disabled)
    val a = t.accessibility!!
    val hidden = a.bool(r, NvTables.Accessibility.HIDDEN) ||
        a.bool(r, NvTables.Accessibility.UNTIL_FOUND) ||
        hiddenStyle
    val presentation = SceneSemantics.isEffectivePresentation(s, t, i, r)
    val rawRole = if (a.isPresent(r, NvTables.Accessibility.ROLE)) a.u32(r, NvTables.Accessibility.ROLE) else null
    val role = if (rawRole == NvTables.Values.AriaRole.PRESENTATION && !presentation) null else rawRole
    if (hidden || presentation) return NvSemantics(role = role, testId = testId, hidden = hidden, disabled = disabled)
    fun optFinite(field: io.github.nativeview.host.FieldSpec): Float? =
        if (a.isPresent(r, field)) a.f32(r, field).takeIf { it.isFinite() } else null
    val resolvedRole = role ?: -1
    val setPos = SceneListSemantics.resolveSetPosition(s, t, a, setSem, i, resolvedRole)
    val posInSet = SceneListSemantics.unpackPosInSet(setPos)
    val setSize = SceneListSemantics.unpackSetSize(setPos)
    val listItemCount = if (role == NvTables.Values.AriaRole.LIST) {
        SceneListSemantics.visibleListItemCount(s, t, a, i)
    } else 0
    val relId = a.u32(r, NvTables.Accessibility.RELATIONS)
    val relBuf = if (relId != 0) {
        resources.resource(relId)?.takeIf { it.kind == SceneAccName.ARIA_RELATIONS_KIND }?.bytes
    } else {
        null
    }
    val label = if (!isNativeComponent) {
        SceneAccName.computeAccessibleName(s, t, relBuf, i, accScratch, !isTextNode)
    } else {
        s.text(a, r, NvTables.Accessibility.LABEL)
    }
    return NvSemantics(
        role = role, label = label, hint = s.text(a, r, NvTables.Accessibility.HINT),
        keyShortcuts = s.text(a, r, NvTables.Accessibility.KEY_SHORTCUTS),
        testId = testId, hidden = false, disabled = disabled,
        current = if (a.isPresent(r, NvTables.Accessibility.CURRENT)) a.u32(r, NvTables.Accessibility.CURRENT) else null,
        valueText = s.text(a, r, NvTables.Accessibility.VALUE_TEXT),
        selected = if (a.isPresent(r, NvTables.Accessibility.SELECTED)) a.u32(r, NvTables.Accessibility.SELECTED) else null,
        live = if (a.isPresent(r, NvTables.Accessibility.LIVE)) a.u32(r, NvTables.Accessibility.LIVE) else null,
        expanded = if (a.isPresent(r, NvTables.Accessibility.EXPANDED)) a.u32(r, NvTables.Accessibility.EXPANDED) else null,
        checked = if (a.isPresent(r, NvTables.Accessibility.CHECKED)) a.u32(r, NvTables.Accessibility.CHECKED) else null,
        valueMin = optFinite(NvTables.Accessibility.VALUE_MIN),
        valueMax = optFinite(NvTables.Accessibility.VALUE_MAX),
        valueNow = optFinite(NvTables.Accessibility.VALUE_NOW),
        required = a.bool(r, NvTables.Accessibility.REQUIRED),
        posInSet = posInSet,
        setSize = setSize,
        listItemCount = listItemCount,
    )
}

internal fun captureBoxShape(resources: NvResourceLookup, resId: Int): NvBoxShape? =
    resources.resource(resId)
        ?.takeIf { it.kind == BoxShapeNative.RESOURCE_KIND }
        ?.let { BoxShapeNative.copyActiveBytes(it.bytes) }
        ?.let(::NvBoxShape)

/** What run [idx] says about the color, thickness and offset of its lines. */
internal fun ParagraphSlabs.runLine(idx: Int): NvTextLine {
    val set = runDecorationSet(idx)
    if (set == 0) return NvTextLine.Auto
    val colored = set and NvRuntimeAbi.TEXT_DECORATION_SET_COLOR != 0
    return NvTextLine(if (colored) runDecorationColor(idx) else null, runDecorationThickness(idx), runUnderlineOffset(idx))
}

/** Reusable zero-alloc deduplicating int scratch buffer for incremental list re-indexing. */
internal class IntSetScratch {
    var ids = IntArray(8)
    var size = 0
    fun clear() { size = 0 }
    fun addUnique(id: Int) {
        for (k in 0 until size) if (ids[k] == id) return
        if (size == ids.size) ids = ids.copyOf(size * 2)
        ids[size++] = id
    }
}

internal inline fun forEachDirtyOrDetachedOwner(
    tr: io.github.nativeview.host.TableReader?,
    body: (Int) -> Unit,
) {
    if (tr == null) return
    for (d in 0 until tr.dirtyCount()) body(tr.dirtyOwner(d))
    for (d in 0 until tr.detachedCount()) body(tr.detachedOwner(d))
}

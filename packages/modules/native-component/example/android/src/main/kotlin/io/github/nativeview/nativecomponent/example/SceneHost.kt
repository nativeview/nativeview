package io.github.nativeview.nativecomponent.example

import android.content.Context
import android.view.View
import android.widget.FrameLayout
import io.github.nativeview.android.NvAndroidComponentRegistry
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.PackedSceneBuilder
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.nativecomponent.NvNativeComponentAndroidComponent
import io.github.nativeview.modules.nativecomponent.NvNativeComponentRegistry
import io.github.nativeview.modules.nativecomponent.generated.NvNativeComponentTables.NativeComponent
import io.github.nativeview.showcase.LocalFrameHost

/** Captured raw custom event delivered through `EventRingWriter` -> `FrameHost.send`. */
data class RecordedCustomEvent(
    val nodeId: Int,
    val name: String,
    val payload: ByteArray,
    val flags: Int,
)

/** Serves the `RatingCard` / banner props resources and routes their custom events. */
private class ShowcaseFrameHost(
    private var onRate: ((RatingCardRateEvent) -> Unit)?,
    private var onReset: (() -> Unit)?,
) : LocalFrameHost() {
    private var nextResId: Int = 1
    private var ratingPropsResId: Int = 0
    private var ratingPropsBytes: ByteArray? = null
    private var bannerPropsResId: Int = 0

    val customEvents = ArrayList<RecordedCustomEvent>()

    fun putRatingProps(props: RatingCardProps): Int {
        val encoded = ShowcaseCodec.encodeRatingCardPropsWords(props)
        val prev = ratingPropsBytes
        if (prev == null || !prev.contentEquals(encoded)) {
            if (ratingPropsResId != 0) remove(ratingPropsResId)
            ratingPropsResId = allocateResId()
            ratingPropsBytes = encoded
            put(ratingPropsResId, NativeComponent.PROPS_RESOURCE_KIND, encoded)
        }
        return ratingPropsResId
    }

    fun ensureBannerProps(): Int {
        if (bannerPropsResId == 0) {
            bannerPropsResId = allocateResId()
            put(
                bannerPropsResId,
                NativeComponent.PROPS_RESOURCE_KIND,
                ShowcaseCodec.encodeBannerPropsWords(reason = "unregistered-fallback", label = UNREGISTERED_BANNER_COMPONENT),
            )
        }
        return bannerPropsResId
    }

    override fun clear() {
        super.clear()
        ratingPropsBytes = null
        ratingPropsResId = 0
        bannerPropsResId = 0
        onRate = null
        onReset = null
    }

    private fun allocateResId(): Int {
        val id = nextResId
        nextResId = if (nextResId == Int.MAX_VALUE) 1 else nextResId + 1
        return id
    }

    override fun onEvents(events: EventRingReader) {
        for (i in 0 until events.count()) {
            val flags = events.flags(i)
            if ((flags and NvAbi.EVENT_FLAG_CUSTOM_NAMED) == 0) continue
            val name = events.customName(i)
            val data = events.customData(i)
            customEvents.add(RecordedCustomEvent(events.node(i), name, data.copyOf(), flags))
            when (name) {
                EVENT_ON_RATE -> onRate?.invoke(ShowcaseCodec.decodeRateEvent(data))
                EVENT_ON_RESET -> onReset?.invoke()
            }
        }
    }
}

/**
 * Hosts a live [NvSceneRenderer] + [NvNativeComponentAndroidComponent] + [NvNativeComponentRegistry]
 * mounting both the registered `RatingCard` view and the unregistered `LegacyUnregisteredBanner`
 * placeholder inside a real `NvSceneView` frame.
 */
class StageHost(
    context: Context,
    val stageRoot: FrameLayout,
    rawDensity: Float,
    onRate: (RatingCardRateEvent) -> Unit,
    onReset: () -> Unit,
) {
    val density: Float = if (rawDensity.isFinite() && rawDensity > 0f) rawDensity else 1f
    val factory: RatingCardFactory = RatingCardFactory()
    val componentRegistry: NvNativeComponentRegistry = NvNativeComponentRegistry()
        .register(RATING_CARD_COMPONENT, factory)
    val component: NvNativeComponentAndroidComponent = NvNativeComponentAndroidComponent(componentRegistry)
    private val backendRegistry: NvAndroidComponentRegistry = NvAndroidComponentRegistry().register(component)
    private val renderer: NvSceneRenderer = NvSceneRenderer(context, stageRoot, this.density, backendRegistry)
    private val frameHost = ShowcaseFrameHost(onRate, onReset)
    private var frameId: Long = 0L

    var isDisposed: Boolean = false
        private set

    internal var lastScene: SceneReader? = null
        private set

    val recordedCustomEvents: List<RecordedCustomEvent>
        get() = frameHost.customEvents

    fun ratingCardView(): RatingCardView? = renderer.viewOf(RATING_CARD_NODE_ID) as? RatingCardView

    fun bannerView(): View? = renderer.viewOf(BANNER_NODE_ID)

    fun apply(
        state: ShowcaseState,
        widthDp: Float = DEFAULT_STAGE_WIDTH_DP,
        heightDp: Float = DEFAULT_STAGE_HEIGHT_DP,
    ) {
        if (isDisposed) return
        val w = if (widthDp.isFinite() && widthDp > 0f) widthDp else DEFAULT_STAGE_WIDTH_DP
        val h = if (heightDp.isFinite() && heightDp > 0f) heightDp else DEFAULT_STAGE_HEIGHT_DP
        val ratingPropsResId = frameHost.putRatingProps(state.toRatingCardProps())
        val bannerPropsResId = frameHost.ensureBannerProps()
        frameId += 1L
        val scene = buildShowcaseFrame(
            frameId = frameId,
            stageW = w,
            stageH = h,
            ratingPropsResId = ratingPropsResId,
            bannerPropsResId = bannerPropsResId,
        )
        lastScene = scene
        renderer.apply(scene, frameHost)
    }

    fun dispose() {
        if (isDisposed) return
        isDisposed = true
        renderer.clear()
        component.clear()
        frameHost.clear()
        lastScene = null
    }

    companion object {
        const val DEFAULT_STAGE_WIDTH_DP: Float = 360f
        const val DEFAULT_STAGE_HEIGHT_DP: Float = 248f

        private const val SCENE_EPOCH: Int = 1
        private const val ROOT_INDEX: Int = 1
        private const val RATING_CARD_INDEX: Int = 2
        private const val BANNER_INDEX: Int = 3
        private const val CAPACITY: Int = 8

        private const val STAGE_BACKDROP_RGBA: Int = 0xFF20110B.toInt() // rgb(11, 17, 32)

        val ROOT_NODE_ID: Int = makeNodeId(ROOT_INDEX)
        val RATING_CARD_NODE_ID: Int = makeNodeId(RATING_CARD_INDEX)
        val BANNER_NODE_ID: Int = makeNodeId(BANNER_INDEX)

        private fun makeNodeId(index: Int): Int = (1 shl SceneReader.INDEX_BITS) or index

        /** Builds root (stage backdrop) -> registered `RatingCard` + unregistered banner `nv.native_component` nodes. */
        private fun buildShowcaseFrame(
            frameId: Long,
            stageW: Float,
            stageH: Float,
            ratingPropsResId: Int,
            bannerPropsResId: Int,
        ): SceneReader {
            val nativeCompSlot = 0
            val visualSlot = 1
            val pad = 12f
            val gap = 12f
            val innerW = (stageW - pad * 2f).coerceAtLeast(80f)
            val bannerH = 56f.coerceAtMost((stageH - pad * 2f - gap) * 0.35f).coerceAtLeast(36f)
            val cardH = (stageH - pad * 2f - gap - bannerH).coerceAtLeast(88f)
            val bannerY = pad + cardH + gap

            val scene = PackedSceneBuilder(CAPACITY, frameId, SCENE_EPOCH)
                .rect(ROOT_INDEX, 0f, 0f, stageW, stageH)
                .node(RATING_CARD_INDEX, ROOT_INDEX, pad, pad, innerW, cardH)
                .node(BANNER_INDEX, ROOT_INDEX, pad, bannerY, innerW, bannerH)
                .primary(RATING_CARD_INDEX, nativeCompSlot)
                .primary(BANNER_INDEX, nativeCompSlot)
                .dirty(RATING_CARD_INDEX, BANNER_INDEX)
                .moved(ROOT_INDEX, RATING_CARD_INDEX, BANNER_INDEX)
            scene.table(NativeComponent.KEY, nativeCompSlot, NativeComponent.WORDS, false)
                .withDefaults(NativeComponent.defaults())
                .set(RATING_CARD_INDEX, NativeComponent.COMPONENT, RATING_CARD_COMPONENT)
                .set(RATING_CARD_INDEX, NativeComponent.PROPS, ratingPropsResId)
                .set(BANNER_INDEX, NativeComponent.COMPONENT, UNREGISTERED_BANNER_COMPONENT)
                .set(BANNER_INDEX, NativeComponent.PROPS, bannerPropsResId)
                .dirtyOwners(RATING_CARD_NODE_ID, BANNER_NODE_ID)
            scene.table(NvTables.Visual.KEY, visualSlot, NvTables.Visual.WORDS, false)
                .withDefaults(NvTables.Visual.defaults())
                .set(ROOT_INDEX, NvTables.Visual.BACKGROUND, STAGE_BACKDROP_RGBA)
                .dirtyOwners(ROOT_NODE_ID)
            return scene.attach(SceneReader())
        }
    }
}

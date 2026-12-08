package io.github.nativeview.haptics.example

import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.HapticStyle
import io.github.nativeview.hybrid.HybridHapticsHost
import io.github.nativeview.hybrid.ImpactStyle
import io.github.nativeview.hybrid.InteractionHaptic
import io.github.nativeview.hybrid.NotificationHaptic

enum class HapticCategory(val label: String) {
    Impact("Impact"),
    Notification("Notification"),
    Selection("Selection"),
    Interaction("Interaction"),
    Prepare("Prepare"),
}

enum class DeclarativeInteraction(
    val tagKey: String,
    val label: String,
    val detail: String,
    val prepareStyle: HapticStyle,
) {
    Tap("tap", "Tap", "PressActivate -> selection()", HapticStyle.Selection),
    PressDown("pressDown", "Press Down", "PressDown -> impact(Light)", HapticStyle.ImpactLight),
    ToggleOn("toggleOn", "Toggle On", "Switch On -> interaction(ToggleOn)", HapticStyle.ToggleOn),
    ToggleOff("toggleOff", "Toggle Off", "Switch Off -> interaction(ToggleOff)", HapticStyle.ToggleOff),
    LongPress("longPress", "Long Press", "LongPress -> interaction(LongPress)", HapticStyle.LongPress),
    Snap("snap", "Scroll Snap", "Detent Settle -> selection()", HapticStyle.Selection),
}

sealed class HapticOutcome {
    data object Dispatched : HapticOutcome() {
        override fun toString(): String = "OK"
    }

    data object Muted : HapticOutcome() {
        override fun toString(): String = "Muted"
    }

    data class Failed(val message: String) : HapticOutcome() {
        override fun toString(): String = "Error: $message"
    }
}

data class HapticLogEntry(
    val id: Int,
    val category: HapticCategory,
    val label: String,
    val detail: String,
    val outcome: HapticOutcome,
) {
    fun formatLine(): String = "#$id [${category.label}] $label ($detail) -> $outcome"
}

class ShowcaseController(
    private val host: HybridHapticsHost,
    private val surfaceToken: Long = DEFAULT_SURFACE_TOKEN,
) {
    var isMuted: Boolean = false
        set(value) {
            if (field != value) {
                field = value
                notifyChanged()
            }
        }

    var autoPrepare: Boolean = false
        set(value) {
            if (field != value) {
                field = value
                notifyChanged()
            }
        }

    var switchOn: Boolean = false
        private set

    var selectedDetent: Int = 2
        private set

    var totalFiredCount: Int = 0
        private set

    var preparedCount: Int = 0
        private set

    var lastError: String? = null
        private set

    var lastErrorStatus: Int? = null
        private set

    private val history = ArrayDeque<HapticLogEntry>(MAX_HISTORY)
    val entries: List<HapticLogEntry>
        get() = history.toList()

    private var nextId: Int = 1

    var onChanged: (() -> Unit)? = null

    fun triggerImpact(style: ImpactStyle) {
        if (autoPrepare && !isMuted) {
            prepareInternal(prepareStyleFor(style))
        }
        dispatchTrigger(
            category = HapticCategory.Impact,
            label = "Impact ${style.name}",
            detail = "impact(${style.name})",
        ) {
            host.impact(surfaceToken, style)
        }
    }

    fun triggerNotification(kind: NotificationHaptic) {
        if (autoPrepare && !isMuted) {
            prepareInternal(prepareStyleFor(kind))
        }
        dispatchTrigger(
            category = HapticCategory.Notification,
            label = "Notify ${kind.name}",
            detail = "notification(${kind.name})",
        ) {
            host.notification(surfaceToken, kind)
        }
    }

    fun triggerSelection() {
        if (autoPrepare && !isMuted) {
            prepareInternal(HapticStyle.Selection)
        }
        dispatchTrigger(
            category = HapticCategory.Selection,
            label = "Selection",
            detail = "selection()",
        ) {
            host.selection(surfaceToken)
        }
    }

    fun triggerDeclarative(interaction: DeclarativeInteraction) {
        if (autoPrepare && !isMuted) {
            prepareInternal(interaction.prepareStyle)
        }
        dispatchTrigger(
            category = HapticCategory.Interaction,
            label = interaction.label,
            detail = interaction.detail,
        ) {
            when (interaction) {
                DeclarativeInteraction.Tap, DeclarativeInteraction.Snap ->
                    host.selection(surfaceToken)
                DeclarativeInteraction.PressDown ->
                    host.impact(surfaceToken, ImpactStyle.Light)
                DeclarativeInteraction.ToggleOn ->
                    host.interaction(surfaceToken, InteractionHaptic.ToggleOn)
                DeclarativeInteraction.ToggleOff ->
                    host.interaction(surfaceToken, InteractionHaptic.ToggleOff)
                DeclarativeInteraction.LongPress ->
                    host.interaction(surfaceToken, InteractionHaptic.LongPress)
            }
        }
    }

    fun setSwitchOn(next: Boolean) {
        if (next == switchOn) return
        switchOn = next
        triggerDeclarative(if (next) DeclarativeInteraction.ToggleOn else DeclarativeInteraction.ToggleOff)
    }

    fun selectSnapDetent(detent: Int) {
        val clamped = detent.coerceIn(0, SNAP_DETENT_COUNT - 1)
        selectedDetent = clamped
        if (autoPrepare && !isMuted) {
            prepareInternal(HapticStyle.Selection)
        }
        dispatchTrigger(
            category = HapticCategory.Interaction,
            label = "Scroll Snap #${clamped + 1}",
            detail = "snap detent ${clamped + 1}/$SNAP_DETENT_COUNT -> selection()",
        ) {
            host.selection(surfaceToken)
        }
    }

    fun prepare(style: HapticStyle) {
        prepareInternal(style)
        notifyChanged()
    }

    fun prepareAllStyles() {
        for (style in HapticStyle.entries) {
            prepareInternal(style)
        }
        notifyChanged()
    }

    fun clearLog() {
        history.clear()
        clearError()
        notifyChanged()
    }

    internal fun restoreToggleState(
        isMuted: Boolean,
        autoPrepare: Boolean,
        switchOn: Boolean,
        selectedDetent: Int,
    ) {
        this.isMuted = isMuted
        this.autoPrepare = autoPrepare
        this.switchOn = switchOn
        this.selectedDetent = selectedDetent.coerceIn(0, SNAP_DETENT_COUNT - 1)
    }

    private fun prepareInternal(style: HapticStyle) {
        val label = "Prepare ${style.name}"
        val detail = "prepare(${style.name})"
        if (isMuted) {
            record(HapticCategory.Prepare, label, detail, HapticOutcome.Muted)
            return
        }
        try {
            host.prepare(surfaceToken, style)
            preparedCount += 1
            clearError()
            record(HapticCategory.Prepare, label, detail, HapticOutcome.Dispatched)
        } catch (e: WireCodec.DirectException) {
            recordFailure(HapticCategory.Prepare, label, detail, e)
        } catch (e: Exception) {
            recordFailure(HapticCategory.Prepare, label, detail, e)
        }
    }

    private fun dispatchTrigger(
        category: HapticCategory,
        label: String,
        detail: String,
        action: () -> Unit,
    ) {
        if (isMuted) {
            record(category, label, detail, HapticOutcome.Muted)
            notifyChanged()
            return
        }
        try {
            action()
            totalFiredCount += 1
            clearError()
            record(category, label, detail, HapticOutcome.Dispatched)
        } catch (e: WireCodec.DirectException) {
            recordFailure(category, label, detail, e)
        } catch (e: Exception) {
            recordFailure(category, label, detail, e)
        }
        notifyChanged()
    }

    private fun clearError() {
        lastError = null
        lastErrorStatus = null
    }

    private fun recordFailure(
        category: HapticCategory,
        label: String,
        detail: String,
        error: WireCodec.DirectException,
    ) {
        val message = formatError(error)
        lastError = message
        lastErrorStatus = error.statusCode()
        record(category, label, detail, HapticOutcome.Failed(message))
    }

    private fun recordFailure(
        category: HapticCategory,
        label: String,
        detail: String,
        error: Exception,
    ) {
        val message = formatError(error)
        lastError = message
        lastErrorStatus = null
        record(category, label, detail, HapticOutcome.Failed(message))
    }

    private fun record(
        category: HapticCategory,
        label: String,
        detail: String,
        outcome: HapticOutcome,
    ) {
        val entry = HapticLogEntry(
            id = nextId++,
            category = category,
            label = label,
            detail = detail,
            outcome = outcome,
        )
        history.addFirst(entry)
        while (history.size > MAX_HISTORY) {
            history.removeLast()
        }
    }

    private fun notifyChanged() {
        onChanged?.invoke()
    }

    companion object {
        const val DEFAULT_SURFACE_TOKEN: Long = 1L
        const val MAX_HISTORY: Int = 60
        const val SNAP_DETENT_COUNT: Int = 5

        fun prepareStyleFor(style: ImpactStyle): HapticStyle = when (style) {
            ImpactStyle.Light -> HapticStyle.ImpactLight
            ImpactStyle.Medium -> HapticStyle.ImpactMedium
            ImpactStyle.Heavy -> HapticStyle.ImpactHeavy
            ImpactStyle.Soft -> HapticStyle.ImpactSoft
            ImpactStyle.Rigid -> HapticStyle.ImpactRigid
        }

        fun prepareStyleFor(kind: NotificationHaptic): HapticStyle = when (kind) {
            NotificationHaptic.Success -> HapticStyle.NotificationSuccess
            NotificationHaptic.Warning -> HapticStyle.NotificationWarning
            NotificationHaptic.Error -> HapticStyle.NotificationError
        }

        fun formatError(error: Throwable): String {
            if (error is WireCodec.DirectException) {
                val statusName = WireCodec.ModStatus.entries
                    .firstOrNull { it.code == error.statusCode() }
                    ?.name
                    ?: "STATUS_${error.statusCode()}"
                return "$statusName (${error.message ?: "direct error"})"
            }
            return error.message ?: error.javaClass.simpleName
        }
    }
}

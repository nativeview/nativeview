package io.github.nativeview.haptics.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.HapticStyle
import io.github.nativeview.hybrid.HapticsClient
import io.github.nativeview.hybrid.HapticsDirectConstants
import io.github.nativeview.hybrid.HapticsProvider
import io.github.nativeview.hybrid.ImpactStyle
import io.github.nativeview.hybrid.InteractionHaptic
import io.github.nativeview.hybrid.NotificationHaptic

/**
 * Minimal in-process [HapticsProvider] for standalone desktop JVM execution
 * (on Android, register `AndroidHapticsHost(context, activity)`).
 */
private class InMemoryHapticsProvider : HapticsProvider {
    val log = mutableListOf<String>()

    override fun impact(surfaceToken: Long, style: ImpactStyle) {
        log.add("impact:${style.name}")
    }
    override fun notification(surfaceToken: Long, kind: NotificationHaptic) {
        log.add("notification:${kind.name}")
    }
    override fun selection(surfaceToken: Long) {
        log.add("selection")
    }
    override fun interaction(surfaceToken: Long, kind: InteractionHaptic) {
        log.add("interaction:${kind.name}")
    }
    override fun prepare(surfaceToken: Long, style: HapticStyle) {
        log.add("prepare:${style.name}")
    }
}

fun main() {
    val provider = InMemoryHapticsProvider()
    NvServiceRegistry.registerProvider(HapticsDirectConstants.SERVICE_ID, provider)

    // #region quickstart
    val haptics = HapticsClient()

    haptics.prepare(HapticStyle.ImpactMedium)
    haptics.impact(ImpactStyle.Medium)
    haptics.notification(NotificationHaptic.Success)
    haptics.selection()
    haptics.interaction(InteractionHaptic.ToggleOn)
    // #endregion quickstart

    check(provider.log.size == 5) { "expected 5 haptic triggers, got ${provider.log.size}" }
    println("Kotlin HapticsClient example passed (${provider.log.size} events)")
}

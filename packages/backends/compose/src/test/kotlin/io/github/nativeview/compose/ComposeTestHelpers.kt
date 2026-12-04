package io.github.nativeview.compose

import io.github.nativeview.android.TestScene as AndroidTestScene
import io.github.nativeview.android.isEvent as androidIsEvent
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.Key64

typealias TestScene = AndroidTestScene

/** Node [id] of the captured state (fails the test when it is absent). */
fun NvSceneState.at(id: Int): NvNode = this[id] ?: error("no node ${Integer.toHexString(id)}")

/** Applies [scene]'s frame to [into] (a fresh state by default) and returns it. */
fun capture(
    scene: TestScene,
    resources: NvResourceLookup,
    into: NvSceneState = NvSceneState(),
    components: NvComposeComponentRegistry = NvComposeComponentRegistry.EMPTY,
): NvSceneState = into.also { NvSceneCapture.capture(scene.reader(), resources, it, components) }

/** True when this `NV0V` v2 batch holds `(table, event)` at [index]. */
fun EventRingReader.isEvent(table: Key64, event: Int, index: Int = 0): Boolean =
    androidIsEvent(table, event, index)

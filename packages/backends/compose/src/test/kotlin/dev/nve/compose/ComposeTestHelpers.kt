package dev.nve.compose

import dev.nve.android.SvgFixture as AndroidSvgFixture
import dev.nve.android.TestScene as AndroidTestScene
import dev.nve.android.imageSourceBytes as androidImageSourceBytes
import dev.nve.android.isEvent as androidIsEvent
import dev.nve.host.EventRingReader
import dev.nve.host.Key64
import java.nio.ByteBuffer

typealias TestScene = AndroidTestScene
typealias SvgFixture = AndroidSvgFixture

/** Node [id] of the captured state (fails the test when it is absent). */
fun NveSceneState.at(id: Int): NveNode = this[id] ?: error("no node ${Integer.toHexString(id)}")

/** Applies [scene]'s frame to [into] (a fresh state by default) and returns it. */
fun capture(
    scene: TestScene,
    resources: NveResourceLookup,
    into: NveSceneState = NveSceneState(),
    components: NveComposeComponentRegistry = NveComposeComponentRegistry.EMPTY,
): NveSceneState = into.also { NveSceneCapture.capture(scene.reader(), resources, it, components) }

/** True when this `NVEV` v2 batch holds `(table, event)` at [index]. */
fun EventRingReader.isEvent(table: Key64, event: Int, index: Int = 0): Boolean =
    androidIsEvent(table, event, index)

/** `ImageSource` `FlatResource` wire bytes (`u32 tag | u32 length | payload zero-padded to 4 B`). */
fun imageSourceBytes(tag: Int, payload: ByteArray): ByteBuffer =
    androidImageSourceBytes(tag, payload)

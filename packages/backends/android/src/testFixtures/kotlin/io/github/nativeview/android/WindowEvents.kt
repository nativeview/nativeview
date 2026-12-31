package io.github.nativeview.android

import io.github.nativeview.host.generated.NvAbi
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** Reads scalar window pushes recorded by the Views and Compose host doubles. */
fun List<Triple<Int, Int, ByteArray?>>.windowWords(event: Int): List<Int> =
    filter { it.first == NvAbi.SERVICE_WINDOW && it.second == event }
        .map { ByteBuffer.wrap(it.third!!).order(ByteOrder.LITTLE_ENDIAN).int }

/** Reads scalar float window pushes (e.g. `EVENT_WINDOW_TEXT_SCALE`) recorded by host doubles. */
fun List<Triple<Int, Int, ByteArray?>>.windowFloats(event: Int): List<Float> =
    filter { it.first == NvAbi.SERVICE_WINDOW && it.second == event }
        .map { ByteBuffer.wrap(it.third!!).order(ByteOrder.LITTLE_ENDIAN).float }

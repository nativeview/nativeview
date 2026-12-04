package io.github.nativeview.modules.image

import java.nio.ByteBuffer
import java.nio.ByteOrder

/** `ImageSource` `FlatResource` wire bytes (`u32 tag | u32 length | payload zero-padded to 4 B`). */
fun imageSourceBytes(tag: Int, payload: ByteArray): ByteBuffer {
    val padded = (payload.size + 3) and 3.inv()
    return ByteBuffer.allocateDirect(8 + padded).order(ByteOrder.LITTLE_ENDIAN).apply {
        putInt(tag).putInt(payload.size).put(payload)
        repeat(padded - payload.size) { put(0.toByte()) }
        flip()
    }
}

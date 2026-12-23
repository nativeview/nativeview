package io.github.nativeview.http

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.WireCodec.ModStatus
import java.io.IOException
import java.net.UnknownServiceException

internal fun failure(status: ModStatus, message: String) = DirectException(status.code, message)

internal fun invalid(message: String) = failure(ModStatus.INVALID_ARG, message)

internal fun unsupported(message: String) = failure(ModStatus.UNSUPPORTED, message)

/** The `NvModStatus` code reported to callers for [error]. */
internal fun statusOf(error: Throwable): Int = when (error) {
    is DirectException -> error.statusCode()
    is Stopped -> if (error.reason == StopCause.Cancelled) ModStatus.CANCELLED.code else ModStatus.IO_ERROR.code
    // Android's network security config refused cleartext traffic.
    is UnknownServiceException -> ModStatus.PERMISSION_DENIED.code
    is IOException -> ModStatus.IO_ERROR.code
    is IllegalArgumentException -> ModStatus.INVALID_ARG.code
    else -> ModStatus.INTERNAL_ERROR.code
}

/** An element count read from disk; a damaged one must not allocate more than the file could hold. */
internal fun WireCodec.Reader.readCount(): Int =
    readU32().also { if (it < 0 || it > remaining()) throw failure(ModStatus.CODEC, "invalid element count") }

/** Spec `u32` fields arrive as signed [Int]s. */
internal val Int.unsigned: Long get() = toLong() and 0xFFFF_FFFFL

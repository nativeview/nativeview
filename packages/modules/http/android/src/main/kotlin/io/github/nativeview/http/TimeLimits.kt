package io.github.nativeview.http

import io.github.nativeview.hybrid.NvHttpPolicy
import io.github.nativeview.hybrid.HttpRequest

/** Time limits of one exchange in milliseconds; `0` sets no limit. */
internal data class TimeLimits(
    val total: Long,
    /** Wait for the response head, counted from the end of the request body. */
    val head: Long = 0,
    /** Longest wait for the next bytes from the server. */
    val idle: Long,
    /** Overrides OkHttp's default connect timeout. */
    val connect: Long = 0,
) {
    companion object {
        fun buffered(req: HttpRequest) = TimeLimits(
            total = req.timeoutMs.unsigned.orElse(NvHttpPolicy.DEFAULT_TIMEOUT_MS),
            idle = req.readTimeoutMs.unsigned,
            connect = req.connectTimeoutMs.unsigned,
        )

        /** An open event stream may stay silent forever, so only the wait for its head is limited. */
        fun stream(req: HttpRequest) = TimeLimits(
            total = req.timeoutMs.unsigned,
            head = if (req.timeoutMs == 0 && req.readTimeoutMs == 0) NvHttpPolicy.DEFAULT_TIMEOUT_MS.toLong() else 0,
            idle = req.readTimeoutMs.unsigned,
            connect = req.connectTimeoutMs.unsigned,
        )

        fun transfer(remainingMs: Long) = TimeLimits(
            total = remainingMs,
            idle = NvHttpPolicy.TRANSFER_IDLE_TIMEOUT_MS.toLong(),
        )

        private fun Long.orElse(standard: Int): Long = if (this != 0L) this else standard.toLong()
    }
}

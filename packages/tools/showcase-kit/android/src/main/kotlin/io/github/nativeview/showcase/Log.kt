package io.github.nativeview.showcase

/** One operation of an action log: `#sequence [action] status: detail`. */
data class LogEntry(
    val sequence: Int,
    val action: String,
    val detail: String,
    val status: String,
)

/** One line of a result log: `#id [OK|ERR] message`. */
data class ResultLogEntry(
    val id: Int,
    val message: String,
    val isError: Boolean,
)

/**
 * Newest-first log keeping at most [capacity] entries; each entry gets the next sequence number
 * (from 1). Not synchronized: callers that log from several threads hold their own lock.
 */
class BoundedLog<T>(private val capacity: Int) {
    private val entries = ArrayDeque<T>()
    private var nextSequence = 1

    /** Snapshot, newest first. */
    val snapshot: List<T> get() = entries.toList()

    /** Prepends the entry [make] builds from the next sequence number, dropping the oldest when full. */
    fun add(make: (sequence: Int) -> T) {
        if (entries.size >= capacity) entries.removeLast()
        entries.addFirst(make(nextSequence++))
    }

    fun clear() = entries.clear()
}

fun BoundedLog<LogEntry>.record(action: String, detail: String, status: String) =
    add { LogEntry(it, action, detail, status) }

fun BoundedLog<ResultLogEntry>.record(message: String, isError: Boolean) =
    add { ResultLogEntry(it, message, isError) }

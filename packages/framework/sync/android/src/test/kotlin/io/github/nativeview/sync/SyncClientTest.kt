package io.github.nativeview.sync

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.Utf8
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.RefusalReason
import io.github.nativeview.hybrid.RoomAccess
import io.github.nativeview.hybrid.RoomDirtyEvent
import io.github.nativeview.hybrid.RoomStatus
import io.github.nativeview.hybrid.SyncAnchorBias
import io.github.nativeview.hybrid.SyncClient
import io.github.nativeview.hybrid.SyncDirectConstants
import io.github.nativeview.hybrid.SyncDocChangedEvent
import io.github.nativeview.hybrid.SyncMarkExpand
import io.github.nativeview.hybrid.SyncOpId
import io.github.nativeview.hybrid.SyncPerson
import io.github.nativeview.hybrid.SyncTextOp
import io.github.nativeview.hybrid.SyncValue
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Test
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList

private fun findRepoRoot(): File? {
    var cur: File? = File(System.getProperty("user.dir") ?: ".").canonicalFile
    while (cur != null) {
        if (File(cur, "Cargo.lock").isFile) return cur
        cur = cur.parentFile
    }
    return null
}

private fun dylibName(stem: String): String {
    val os = (System.getProperty("os.name") ?: "").lowercase()
    return when {
        os.contains("win") -> "$stem.dll"
        os.contains("mac") -> "lib$stem.dylib"
        else -> "lib$stem.so"
    }
}

/**
 * In-memory wire transport verifying [SyncClient]'s generated EXT-3/4/5 wire codecs when
 * `NV_ANDROID_SHELL_LIB` is not present.
 */
private class LoopbackSyncTransport : NvTransport {
    private val listeners = CopyOnWriteArrayList<NvTransport.EventListener>()
    private val values = LinkedHashMap<String, SyncValue>()
    private var nextRoom = 1L
    val rooms = mutableMapOf<Long, String>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != SyncDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        return when (methodId) {
            SyncDirectConstants.METHOD_CREATE_ROOM -> {
                if (request.isEmpty() || !Utf8.isValid(request, 0, request.size)) {
                    throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "expected a nonempty UTF-8 room name")
                }
                val id = nextRoom++
                rooms[id] = String(request, Charsets.UTF_8)
                WireCodec.Writer().apply { putU64(id) }.toByteArray()
            }
            SyncDirectConstants.METHOD_DESTROY_ROOM -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64()
                r.requireEnd()
                if (rooms.remove(id) == null) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                }
                ByteArray(0)
            }
            SyncDirectConstants.METHOD_SET_LWW -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64()
                val key = r.readStr()
                val value = SyncValue.decodeWire(r)
                r.readU64()
                r.requireEnd()
                if (!rooms.contains(id)) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                }
                values[key] = value
                val evBytes = WireCodec.Writer().apply {
                    SyncDocChangedEvent(
                        RoomDirtyEvent(id, listOf(key), RoomStatus.Offline),
                    ).encodeWire(this)
                }.toByteArray()
                for (l in listeners) {
                    l.onEvent(SyncDirectConstants.EVENT_DOC_CHANGED, 0, evBytes)
                }
                WireCodec.Writer().apply { SyncOpId(1L, 1L).encodeWire(this) }.toByteArray()
            }
            SyncDirectConstants.METHOD_GET_LWW -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64()
                val key = r.readStr()
                r.requireEnd()
                if (!rooms.contains(id)) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                }
                val v = values[key]
                WireCodec.Writer().apply {
                    if (v == null) putU8(0) else {
                        putU8(1)
                        v.encodeWire(this)
                    }
                }.toByteArray()
            }
            SyncDirectConstants.METHOD_LIVE_ROOM_COUNT -> {
                WireCodec.Writer().apply { putU32(rooms.size) }.toByteArray()
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "method $methodId")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        onComplete.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, ByteArray(0))
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription {
        listeners.add(listener)
        return NvTransport.EventSubscription { listeners.remove(listener) }
    }
}

/** Collectors on `runBlocking`'s loop take turns with their caller: after a few turns each has subscribed and seen what was sent. */
private suspend fun letCollectorsRun() = repeat(8) { yield() }

class SyncClientTest {
    private fun assertRoomNames(client: SyncClient, transport: NvTransport) {
        val empty = assertThrows(DirectException::class.java) { client.createRoom("") }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, empty.statusCode())
        val malformed = assertThrows(DirectException::class.java) {
            transport.invokeSync(SyncDirectConstants.SERVICE_ID, SyncDirectConstants.METHOD_CREATE_ROOM, byteArrayOf(-1))
        }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, malformed.statusCode())
        assertEquals(0, client.liveRoomCount())
        for (name in listOf("東京", "🚀")) {
            client.createRoom(name).use {
                assertEquals(1, client.liveRoomCount())
                if (transport is LoopbackSyncTransport) assertEquals(name, transport.rooms.values.single())
            }
            assertEquals(0, client.liveRoomCount())
        }
    }

    @Test
    fun syncClientWireCodecAndEventFlowRoundTrip(): Unit = runBlocking {
        val transport = LoopbackSyncTransport()
        SyncClient(transport).use { client ->
            val ev1 = async {
                withTimeout(5_000) { client.docChanged.take(2).toList() }
            }
            val ev2 = async {
                withTimeout(5_000) { client.docChanged.first() }
            }
            letCollectorsRun()

            assertRoomNames(client, transport)
            val name = "design-review-東京"
            client.createRoom(name).use { room ->
                assertEquals(name, transport.rooms.values.single())
                assertEquals(1, client.liveRoomCount())
                val vText: SyncValue = SyncValue.Text("Launch Plan")
                val vBytes: SyncValue = SyncValue.Bytes(byteArrayOf(1, 2, 3))
                client.setLww(room, "title", vText, 1_000L)
                client.setLww(room, "blob", vBytes, 1_001L)
                assertEquals(vText, client.getLww(room, "title"))
                val gotBytes = client.getLww(room, "blob") as SyncValue.Bytes
                assertArrayEquals(byteArrayOf(1, 2, 3), gotBytes.value)
            }
            assertEquals(0, client.liveRoomCount())
            assertEquals(2, ev1.await().size)
            assertEquals("title", ev2.await().ev.changedKeys.first())

            assertThrows(Exception::class.java) {
                SyncValue.decodeWire(WireCodec.Reader(byteArrayOf(-1)))
            }
        }
    }

    @Test
    fun everyRoomStatusSurvivesTheWire() {
        for (status in RoomStatus.entries) {
            val written = WireCodec.Writer().apply {
                RoomDirtyEvent(1L, listOf("key"), status).encodeWire(this)
            }.toByteArray()
            assertEquals(status, RoomDirtyEvent.decodeWire(WireCodec.Reader(written)).status)
        }
        assertEquals(RoomStatus.Refused, RoomStatus.fromRaw(4))
    }

    @Test
    fun syncClientOverLiveJniNvTransportCallsRustEngine(): Unit = runBlocking {
        val repo = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_SYNC_LIB")
            ?: System.getenv("NV_SYNC_DYLIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nativeview_sync")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build sync` to run live JniNvTransport test",
        )

        SyncModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)
        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        assertTrue(handle != 0L, "NativeRuntime.create failed")

        try {
            JniNvTransport(handle).use { tx ->
                SyncClient(tx).use { client ->
                    assertRoomNames(client, tx)
                    val docEv = async {
                        withTimeout(5_000) { client.docChanged.first() }
                    }
                    val presEv = async {
                        withTimeout(5_000) { client.presenceChanged.first() }
                    }
                    letCollectorsRun()

                    val alice = client.createRoom("design-review")
                    val bob = client.createRoom("design-review")
                    try {
                        assertEquals(RoomStatus.Offline, client.status(alice))
                        client.setLww(alice, "title", SyncValue.Text("Launch Plan"), 1_000L)
                        client.setLww(alice, "flag", SyncValue.Bool(true), 1_001L)
                        client.setLww(alice, "count", SyncValue.Int64(-7L), 1_002L)
                        assertEquals(SyncValue.Text("Launch Plan"), client.getLww(alice, "title"))
                        assertEquals(SyncValue.Int64(-7L), client.getLww(alice, "count"))

                        val op1 = client.listPush(alice, "tasks", SyncValue.Text("Ship SDK"))
                        client.listPush(alice, "tasks", SyncValue.Text("Write docs"))
                        client.listDelete(alice, "tasks", op1)
                        val items = client.listRead(alice, "tasks")
                        assertEquals(1, items.size)
                        assertEquals(SyncValue.Text("Write docs"), items[0].value)

                        client.counterIncrement(alice, "likes", 10L)
                        client.counterDecrement(alice, "likes", 3L)
                        val snap = client.exportSnapshot(alice)
                        client.ingestSyncFrame(bob, snap, 2_000L)
                        assertEquals(7L, client.counterValue(bob, "likes"))

                        // Collaborative text: edits, marks, range diffs, anchors, undo/redo, convergence.
                        val rev1 = client.textEdit(
                            alice,
                            "notes.body",
                            listOf(SyncTextOp.Insert(0, "hello world")),
                            false,
                            2_100L,
                        )
                        assertEquals("hello world", client.textRead(alice, "notes.body"))
                        val anchor = client.textAnchor(alice, "notes.body", 6, SyncAnchorBias.After)
                        client.textEdit(
                            alice,
                            "notes.body",
                            listOf(
                                SyncTextOp.Insert(0, "say "),
                                SyncTextOp.Mark(4, 9, 1, SyncMarkExpand.After, SyncValue.Bool(true)),
                            ),
                            false,
                            2_110L,
                        )
                        assertEquals("say hello world", client.textRead(alice, "notes.body"))
                        val resolved = client.textResolveAnchor(alice, "notes.body", anchor)
                        assertNotNull(resolved)
                        assertEquals(10, resolved!!.offset)
                        assertEquals(false, resolved.gone)
                        val marks = client.textMarks(alice, "notes.body", 0, 15)
                        assertEquals(1, marks.size)
                        assertEquals(SyncMarkExpand.After, marks[0].expand)
                        val tdelta = client.textChangesSince(alice, "notes.body", rev1)
                        assertTrue(tdelta.changes.size >= 2)
                        assertTrue(client.textCanUndo(alice))
                        assertTrue(client.textUndo(alice, 2_120L))
                        assertEquals("hello world", client.textRead(alice, "notes.body"))
                        assertTrue(client.textCanRedo(alice))
                        assertTrue(client.textRedo(alice, 2_130L))
                        assertEquals("say hello world", client.textRead(alice, "notes.body"))
                        client.ingestSyncFrame(bob, client.exportSnapshot(alice), 2_140L)
                        assertEquals("say hello world", client.textRead(bob, "notes.body"))

                        val meta = "alice".toByteArray(Charsets.UTF_8)
                        client.setPresenceMeta(alice, meta)
                        client.setCursor(alice, 40f, 80f)
                        val pframe = client.pollPresenceFrame(alice, 3_000L)
                        assertNotNull(pframe)
                        assertEquals(1, client.ingestPresenceFrame(bob, pframe!!, 3_010L))

                        val gotDoc = docEv.await()
                        assertTrue(gotDoc.ev.changedKeys.isNotEmpty())
                        val gotPres = presEv.await()
                        assertEquals(1, gotPres.peers.size)
                        assertArrayEquals(meta, gotPres.peers[0].meta)
                    } finally {
                        // A refused join is reported. Header and refusal keep their layout in
                        // every version: the header of the join with operation 7, no operation id,
                        // one id, reason, reserved, detail.
                        client.connect(alice)
                        assertEquals(RoomStatus.Connecting, client.status(alice))
                        val refusal = client.popSyncOutbound(alice)!!.copyOf(12).copyOf(38)
                        refusal[1] = 7
                        refusal[28] = 1
                        refusal[32] = 8
                        client.ingestSyncFrame(alice, refusal, 3_020)
                        assertEquals(RoomStatus.Refused, client.status(alice))
                        assertEquals(
                            RefusalReason.UnsupportedVersion,
                            client.refusal(alice)?.reason,
                        )
                        assertEquals(RoomAccess.ReadWrite, client.access(alice))

                        // The room says that peer 2 is "Ann", with id "a": operation 8, then the
                        // update.
                        assertEquals(null, client.person(alice, 2L))
                        val people = refusal.copyOf(12) + byteArrayOf(
                            0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0,
                            97, 3, 0, 0, 0, 65, 110, 110, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0,
                            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                        )
                        people[1] = 8
                        client.ingestSyncFrame(alice, people, 3_030)
                        assertEquals(SyncPerson("a", "Ann", null), client.person(alice, 2L))

                        alice.close()
                        bob.close()
                    }
                    assertEquals(0, client.liveRoomCount())
                    assertThrows(DirectException::class.java) { client.status(alice) }
                }
            }
        } finally {
            NativeRuntime.destroy(handle)
        }
    }
}

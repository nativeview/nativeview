package dev.nve.host;

import dev.nve.host.generated.NveRuntimeAbi;

import java.nio.Buffer;
import java.nio.ByteBuffer;

/** The frame's per-node table commands ({@code NveSceneView::commands} + payload bytes), validated on attach. */
public final class CommandSlab {
    private static final int SIZE = NveRuntimeAbi.SIZEOF_TABLE_COMMAND;

    private ByteBuffer commands;
    private int commandsBase;
    private int count;
    private ByteBuffer bytes;
    private int bytesBase;
    private int bytesLen;

    /** Validates every payload range against {@code payloadN} bytes and binds both slabs. */
    void attach(ByteBuffer cmds, int n, ByteBuffer payload, int payloadN) {
        SceneReader.requireBytes(cmds, (long) n * SIZE, "commands");
        SceneReader.requireBytes(payload, payloadN, "commandBytes");
        final ByteBuffer c = SceneReader.le(cmds);
        final int cBase = SceneReader.base(cmds);
        for (int i = 0; i < n; i++) {
            final int at = cBase + i * SIZE;
            final int off = c.getInt(at + NveRuntimeAbi.TABLE_COMMAND_OFFSET_PAYLOAD_OFF);
            final int len = c.getInt(at + NveRuntimeAbi.TABLE_COMMAND_OFFSET_PAYLOAD_LEN);
            if (off < 0 || len < 0 || off > payloadN || len > payloadN - off) {
                throw new SceneException(SceneException.Kind.INVALID_COMMAND, "command " + i + " payload ["
                        + Integer.toUnsignedString(off) + ", +" + Integer.toUnsignedString(len) + ") of " + payloadN);
            }
        }
        commands = c;
        commandsBase = cBase;
        count = n;
        bytes = SceneReader.le(payload);
        bytesBase = SceneReader.base(payload);
        bytesLen = payloadN;
    }

    void detach() {
        commands = bytes = null;
        commandsBase = count = bytesBase = bytesLen = 0;
    }

    public int count() {
        return count;
    }

    public int bytesLen() {
        return bytesLen;
    }

    public Key64 tableKey(int i) {
        final int lo = commands.getInt(at(i, NveRuntimeAbi.TABLE_COMMAND_OFFSET_TABLE_KEY_LO));
        final int hi = commands.getInt(at(i, NveRuntimeAbi.TABLE_COMMAND_OFFSET_TABLE_KEY_HI));
        return Key64.of((Integer.toUnsignedLong(hi) << 32) | Integer.toUnsignedLong(lo));
    }

    public int nodeId(int i) {
        return commands.getInt(at(i, NveRuntimeAbi.TABLE_COMMAND_OFFSET_NODE));
    }

    public int op(int i) {
        return commands.getInt(at(i, NveRuntimeAbi.TABLE_COMMAND_OFFSET_OP));
    }

    public int payloadOffset(int i) {
        return commands.getInt(at(i, NveRuntimeAbi.TABLE_COMMAND_OFFSET_PAYLOAD_OFF));
    }

    public int payloadLen(int i) {
        return commands.getInt(at(i, NveRuntimeAbi.TABLE_COMMAND_OFFSET_PAYLOAD_LEN));
    }

    /** A copy of command {@code i}'s payload. */
    public byte[] payload(int i) {
        final int off = payloadOffset(i);
        final int len = payloadLen(i);
        final byte[] out = new byte[len];
        if (len == 0) return out;
        final ByteBuffer view = bytes.duplicate();
        ((Buffer) view).position(bytesBase + off);
        view.get(out, 0, len);
        return out;
    }

    private int at(int i, int offset) {
        if (i < 0 || i >= count) throw new IndexOutOfBoundsException("command " + i + " of " + count);
        return commandsBase + i * SIZE + offset;
    }
}

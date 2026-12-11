package io.github.nativeview.host;

import java.lang.ref.WeakReference;
import java.nio.ByteBuffer;

/**
 * Epoch-stamped validation cache for {@link SceneReader#attach(long[], ByteBuffer[])}.
 *
 * <p>Skips O({@code text_slab_len}) UTF-8 validation and O({@code node_capacity + paragraphs})
 * paragraph slab validation on steady-state frames when {@code scene_epoch}, the monotonic
 * non-zero producer epochs ({@code text_slab_epoch} / {@code paragraph_epoch}), and every backing
 * {@link ByteBuffer} identity, base position, and byte length match the previously accepted frame.
 * Holds {@link WeakReference}s so {@link SceneReader#detach()} never pins released buffers.
 */
final class SceneValidationCache {
    private boolean valid;
    private int sceneEpoch;
    private long textSlabEpoch;
    private WeakReference<ByteBuffer> textBuf;
    private int textBase;
    private int textLen;
    private long paragraphEpoch;
    private int nodeCapacity;
    private WeakReference<ByteBuffer> n2pBuf;
    private int n2pBase;
    private int n2pLen;
    private WeakReference<ByteBuffer> paraBuf;
    private int paraBase;
    private int paraCount;
    private WeakReference<ByteBuffer> runBuf;
    private int runBase;
    private int runCount;
    private WeakReference<ByteBuffer> paraTextBuf;
    private int paraTextBase;
    private int paraTextLen;
    boolean lastTextSlabCached;
    boolean lastParagraphCached;

    void reset() {
        valid = false;
        sceneEpoch = 0;
        textSlabEpoch = 0L;
        textBuf = null;
        textBase = textLen = 0;
        paragraphEpoch = 0L;
        nodeCapacity = 0;
        n2pBuf = paraBuf = runBuf = paraTextBuf = null;
        n2pBase = n2pLen = paraBase = paraCount = runBase = runCount = paraTextBase = paraTextLen = 0;
        lastTextSlabCached = false;
        lastParagraphCached = false;
    }

    private static boolean sameBuf(WeakReference<ByteBuffer> ref, ByteBuffer buf) {
        return ref == null ? buf == null : ref.get() == buf;
    }

    private static WeakReference<ByteBuffer> updateRef(WeakReference<ByteBuffer> prev, ByteBuffer buf) {
        if (buf == null) return null;
        return (prev != null && prev.get() == buf) ? prev : new WeakReference<>(buf);
    }

    boolean matchesTextSlab(int epoch, long tEpoch, ByteBuffer buf, int bBase, int len) {
        return valid && sceneEpoch == epoch && tEpoch != 0L && textSlabEpoch == tEpoch
                && textLen == len && textBase == bBase && sameBuf(textBuf, buf);
    }

    boolean matchesParagraphs(
            boolean textMatched,
            long pEpoch,
            int cap,
            ByteBuffer n2p,
            int nBase,
            int nLen,
            ByteBuffer spans,
            int sBase,
            int sCount,
            ByteBuffer runs,
            int rBase,
            int rCount,
            ByteBuffer pText,
            int ptBase,
            int ptLen) {
        return textMatched && pEpoch != 0L && paragraphEpoch == pEpoch && nodeCapacity == cap
                && n2pLen == nLen && n2pBase == nBase && sameBuf(n2pBuf, n2p)
                && paraCount == sCount && paraBase == sBase && sameBuf(paraBuf, spans)
                && runCount == rCount && runBase == rBase && sameBuf(runBuf, runs)
                && paraTextLen == ptLen && paraTextBase == ptBase && sameBuf(paraTextBuf, pText);
    }

    void commit(
            int epoch,
            long tEpoch,
            ByteBuffer tBuf,
            int tBase,
            int tLen,
            long pEpoch,
            int cap,
            ByteBuffer n2p,
            int nBase,
            int nLen,
            ByteBuffer spans,
            int sBase,
            int sCount,
            ByteBuffer runs,
            int rBase,
            int rCount,
            ByteBuffer pText,
            int ptBase,
            int ptLen,
            boolean textCached,
            boolean paraCached) {
        valid = true;
        sceneEpoch = epoch;
        textSlabEpoch = tEpoch;
        textBuf = updateRef(textBuf, tBuf);
        textBase = tBase;
        textLen = tLen;
        paragraphEpoch = pEpoch;
        nodeCapacity = cap;
        n2pBuf = updateRef(n2pBuf, n2p);
        n2pBase = nBase;
        n2pLen = nLen;
        paraBuf = updateRef(paraBuf, spans);
        paraBase = sBase;
        paraCount = sCount;
        runBuf = updateRef(runBuf, runs);
        runBase = rBase;
        runCount = rCount;
        paraTextBuf = updateRef(paraTextBuf, pText);
        paraTextBase = ptBase;
        paraTextLen = ptLen;
        lastTextSlabCached = textCached;
        lastParagraphCached = paraCached;
    }
}

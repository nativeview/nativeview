package io.github.nativeview.host;

import java.util.Arrays;

/** One point for each of a few nodes. It allocates only when there are more of them than ever before. */
final class NodePoints {
    private int[] ids = new int[4];
    private float[] points = new float[8];
    private int count;

    int count() { return count; }
    int id(int at) { return ids[at]; }
    float x(int at) { return points[at * 2]; }
    float y(int at) { return points[at * 2 + 1]; }

    int indexOf(int id) {
        for (int at = 0; at < count; at++) if (ids[at] == id) return at;
        return -1;
    }

    /** The last point of a node counts. */
    void put(int id, float x, float y) {
        int at = indexOf(id);
        if (at < 0) {
            at = count++;
            if (at == ids.length) {
                ids = Arrays.copyOf(ids, at * 2);
                points = Arrays.copyOf(points, at * 4);
            }
            ids[at] = id;
        }
        points[at * 2] = x;
        points[at * 2 + 1] = y;
    }

    /** The last one takes the place of the one at {@code at}. */
    void removeAt(int at) {
        count--;
        ids[at] = ids[count];
        points[at * 2] = points[count * 2];
        points[at * 2 + 1] = points[count * 2 + 1];
    }

    void clear() { count = 0; }
}

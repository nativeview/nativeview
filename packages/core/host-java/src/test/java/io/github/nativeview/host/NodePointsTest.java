package io.github.nativeview.host;

/** {@link NodePoints} keeps the last point of each node. */
final class NodePointsTest {
    private NodePointsTest() {}

    static void run(Check c) {
        final NodePoints points = new NodePoints();
        c.eq(points.indexOf(7), -1, "empty");
        for (int id = 1; id <= 9; id++) points.put(id, id, -id);
        points.put(3, 30f, 31f);
        c.eq(points.count(), 9, "one point for each node, also past the first room");
        for (int id = 1; id <= 9; id++) {
            final int at = points.indexOf(id);
            c.eq(points.id(at), id, "id " + id);
            c.that(points.x(at) == (id == 3 ? 30f : id) && points.y(at) == (id == 3 ? 31f : -id), "the last point of " + id);
        }
        points.removeAt(points.indexOf(1));
        points.removeAt(points.indexOf(9));
        points.removeAt(points.count() - 1);
        c.eq(points.count(), 6, "three are gone");
        c.that(points.indexOf(1) < 0 && points.indexOf(9) < 0, "those that were removed");
        c.that(points.x(points.indexOf(3)) == 30f && points.y(points.indexOf(3)) == 31f, "the others keep their points");
        for (int at = points.count() - 1; at >= 0; at--) points.removeAt(at);
        c.eq(points.count(), 0, "from the last to the first");
        points.put(5, 1f, 2f);
        points.clear();
        c.eq(points.indexOf(5), -1, "cleared");
        if (!Alloc.supported()) return;
        c.eq(Alloc.bytes(() -> {
            for (int id = 1; id <= 8; id++) points.put(id, id, id);
            for (int step = 0; step < 100; step++) points.put(step % 8 + 1, step, step);
            points.clear();
        }), 0L, "no allocation once there is room");
    }
}

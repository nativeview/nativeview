import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_native_component_flutter/nativeview_native_component_flutter.dart';

final _shape = TableShape(
  NativeComponentTable.key,
  NativeComponentTable.words,
  !NativeComponentTable.dense,
  NativeComponentTable.defaults,
);

final class _FakeController extends ChangeNotifier implements NvCanvasController {
  _FakeController(this._scene);

  SceneReader _scene;
  final Map<int, (Key64, Uint8List)> payloads = <int, (Key64, Uint8List)>{};
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
  final ValueNotifier<int> _closeTarget = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  bool _disposed = false;

  void publish(SceneReader next) {
    _scene = next;
    notifyListeners();
  }

  @override
  bool get isDisposed => _disposed;
  @override
  bool get isAbsorbingFrame => false;
  @override
  bool get isPairConnected => false;
  @override
  bool get dispatchIsSynchronous => true;
  @override
  ValueListenable<int> get closeRequestTarget => _closeTarget;
  @override
  ValueListenable<int> get focusedNode => _focused;
  @override
  int get focusedNodeId => _focused.value;
  @override
  String? get defaultFontFamily => null;
  @override
  NvSceneResources get resources => InMemorySceneResources(payloads);
  @override
  T withTree<T>(T Function(NvSceneTree tree) read) => read(NvSceneTree(_scene));
  @override
  void dispatch(List<RuntimeEvent> events) => dispatched.addAll(events);
  @override
  void reportFocus(int nodeId, {required bool focused}) {}
  @override
  void setViewport(Size size, double devicePixelRatio) {}
  @override
  void setGestureSettings({required double touchSlop}) {}
  @override
  void setReducedMotion(bool reduced) {}
  @override
  int? pressHit(Offset point) => 0;
  @override
  void focusOnPress(int hit) {}
  @override
  int? scrollableAt(Offset point) => null;
  @override
  bool isBlockedByModalBackdrop(Offset point) => false;
  @override
  bool forwardCloseKey(String key, {String code = '', required bool down, bool repeat = false}) => false;
  @override
  bool forwardCloseKeyPress(String key, {String code = ''}) => false;
  @override
  bool forwardKey(String key, String code, {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0}) => false;
  @override
  void dispose() {
    _disposed = true;
    _closeTarget.dispose();
    _focused.dispose();
    super.dispose();
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

SceneReader _scene(String name, int props, {int frameId = 1}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 300, 160));
  final n = b.node(const Rect.fromLTWH(10, 10, 200, 60), parent: root);
  b
    ..str(_shape, n, NativeComponentTable.component, name)
    ..bits(_shape, n, NativeComponentTable.props, props);
  return b.build(frameId: Key64(frameId, 0));
}

/// Records builds; the built widget's emit is captured for the test to call.
final class _Recorder {
  final List<List<int>> builds = <List<int>>[];
  final List<String> disposed = <String>[];
  NvNativeComponentEmit? emit;

  NvNativeComponentBuilder builder(String tag) => (context, props, emit) {
        builds.add(props.toList());
        this.emit = emit;
        return _Probe(tag: tag, onDispose: disposed.add);
      };
}

class _Probe extends StatefulWidget {
  const _Probe({required this.tag, required this.onDispose});
  final String tag;
  final void Function(String) onDispose;
  @override
  State<_Probe> createState() => _ProbeState();
}

class _ProbeState extends State<_Probe> {
  @override
  void dispose() {
    widget.onDispose(widget.tag);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Text(widget.tag, textDirection: TextDirection.ltr);
}

Widget _canvas(_FakeController c, NvNativeComponentRegistry<NvNativeComponentBuilder> r) => Directionality(
      textDirection: TextDirection.ltr,
      child: SizedBox(
        width: 300,
        height: 160,
        child: NvCanvasView(controller: c, overlays: <NvTableOverlay<NvOverlayNodeSnapshot>>[
          NvNativeComponentFlutterOverlay(registry: r),
        ]),
      ),
    );

Uint8List _bytes(List<int> b) => Uint8List.fromList(b);

void main() {
  testWidgets('registered builder gets props, rebuilds on change, recreates on rename', (tester) async {
    final rec = _Recorder();
    final r = NvNativeComponentRegistry<NvNativeComponentBuilder>()
      ..register('RNGauge', rec.builder('gauge'))
      ..register('Other', rec.builder('other'));
    final c = _FakeController(_scene('RNGauge', 7));
    addTearDown(c.dispose);
    c.payloads[7] = (NativeComponentTable.propsResourceKind, nvNativeComponentEncodePropsWords(_bytes([1, 2])));

    await tester.pumpWidget(_canvas(c, r));
    await tester.pump();
    expect(find.text('gauge'), findsOneWidget);
    expect(rec.builds.last, [1, 2]);
    expect(tester.getTopLeft(find.text('gauge')).dx, greaterThanOrEqualTo(10));

    c.payloads[8] = (NativeComponentTable.propsResourceKind, nvNativeComponentEncodePropsWords(_bytes([3])));
    c.publish(_scene('RNGauge', 8, frameId: 2));
    await tester.pump();
    expect(rec.builds.last, [3]);
    expect(rec.disposed, isEmpty, reason: 'a props change keeps the widget state');

    c.publish(_scene('Other', 8, frameId: 3));
    await tester.pump();
    expect(find.text('other'), findsOneWidget);
    expect(rec.disposed, ['gauge'], reason: 'a name change recreates the widget');
  });

  testWidgets('foreign-kind props read as empty', (tester) async {
    final rec = _Recorder();
    final r = NvNativeComponentRegistry<NvNativeComponentBuilder>()..register('A', rec.builder('a'));
    final c = _FakeController(_scene('A', 4));
    addTearDown(c.dispose);
    c.payloads[4] = (const Key64(1, 2), _bytes([9]));
    await tester.pumpWidget(_canvas(c, r));
    await tester.pump();
    expect(rec.builds.last, isEmpty);
  });

  testWidgets('emit sends a non-bubbling custom event with payload and stops after dispose', (tester) async {
    final rec = _Recorder();
    final r = NvNativeComponentRegistry<NvNativeComponentBuilder>()..register('RNSwitch', rec.builder('switch'));
    final c = _FakeController(_scene('RNSwitch', 0));
    addTearDown(c.dispose);
    await tester.pumpWidget(_canvas(c, r));
    await tester.pump();

    final emit = rec.emit!;
    expect(emit('onChange', _bytes([5, 6])), isTrue);
    final ev = c.dispatched.single;
    expect(ev.name, 'onChange');
    expect(ev.data, [5, 6]);
    expect(ev.flags & nvEventFlagNoBubble, isNot(0));
    expect(emit(''), isFalse);

    c.publish(_scene('Gone', 0, frameId: 2));
    await tester.pump();
    expect(emit('onChange'), isFalse);
    expect(c.dispatched, hasLength(1));
  });

  testWidgets('unregistered and oversized names show the placeholder', (tester) async {
    final r = NvNativeComponentRegistry<NvNativeComponentBuilder>();
    final long = 'x' * (NvNativeComponentPolicy.nativeComponentMaxNameBytes + 1);
    r.register(long, _Recorder().builder('never'));
    final c = _FakeController(_scene('Missing', 0));
    addTearDown(c.dispose);
    await tester.pumpWidget(_canvas(c, r));
    await tester.pump();
    expect(find.text('Unregistered native component: Missing'), findsOneWidget);
    expect(NvNativeComponentPlaceholder.warnOnce('Missing'), isFalse, reason: 'already warned once');

    c.publish(_scene(long, 0, frameId: 2));
    await tester.pump();
    expect(find.text('never'), findsNothing);
    expect(find.byType(NvNativeComponentPlaceholder), findsOneWidget);
  });

  test('placeholder colors unpack engine RGBA words', () {
    expect(NvNativeComponentPlaceholder.fill, const Color(0x26D946EF));
    expect(NvNativeComponentPlaceholder.stroke, const Color(0xFFA21CAF));
    expect(NvNativeComponentPlaceholder.rgbaColor(0x80010203), const Color(0x80030201));
  });

  testWidgets('RatingCard RN dogfood widget decodes props, updates live, and emits onRate/onReset', (tester) async {
    Uint8List encodeRatingProps(String title, int rating, String variant, {required bool interactive}) {
      final w = BinWriter();
      final m = w.beginMap(5);
      w
        ..writeMapKey('title')
        ..writeStr(title)
        ..writeMapKey('rating')
        ..writeI64(rating)
        ..writeMapKey('maxRating')
        ..writeI64(5)
        ..writeMapKey('interactive')
        ..writeBool(interactive)
        ..writeMapKey('variant')
        ..writeStr(variant)
        ..end(m);
      return nvNativeComponentEncodePropsWords(w.toBytes());
    }

    String decodeSummary(Uint8List bytes) {
      var title = 'RatingCard';
      var rating = 3;
      var maxRating = 5;
      var interactive = true;
      var variant = 'detailed';
      if (bytes.isEmpty) return '$title [$rating/$maxRating] $variant interactive';
      final r = BinReader(bytes);
      r.readMapScope((count) {
        for (var i = 0; i < count; i++) {
          switch (r.readMapKey()) {
            case 'title':
              title = r.readStr();
            case 'rating':
              rating = r.readI64();
            case 'maxRating':
              maxRating = r.readI64();
            case 'interactive':
              interactive = r.readBool();
            case 'variant':
              variant = r.readStr();
            default:
              r.skipValue();
          }
        }
      });
      return '$title [$rating/$maxRating] $variant ${interactive ? 'interactive' : 'readonly'}';
    }

    NvNativeComponentEmit? capturedEmit;
    final r = NvNativeComponentRegistry<NvNativeComponentBuilder>()
      ..register('RatingCard', (context, props, emit) {
        capturedEmit = emit;
        return Text(decodeSummary(props), textDirection: TextDirection.ltr);
      });

    final c = _FakeController(_scene('RatingCard', 20));
    addTearDown(c.dispose);
    c.payloads[20] = (
      NativeComponentTable.propsResourceKind,
      encodeRatingProps('Release Readiness', 3, 'detailed', interactive: true),
    );

    await tester.pumpWidget(_canvas(c, r));
    await tester.pump();
    expect(find.text('Release Readiness [3/5] detailed interactive'), findsOneWidget);

    c.payloads[21] = (
      NativeComponentTable.propsResourceKind,
      encodeRatingProps('Audio Engine Latency', 4, 'compact', interactive: false),
    );
    c.publish(_scene('RatingCard', 21, frameId: 2));
    await tester.pump();
    expect(find.text('Audio Engine Latency [4/5] compact readonly'), findsOneWidget);

    final ew = BinWriter();
    final em = ew.beginMap(3);
    ew
      ..writeMapKey('rating')
      ..writeI64(5)
      ..writeMapKey('previousRating')
      ..writeI64(4)
      ..writeMapKey('source')
      ..writeStr('flutter')
      ..end(em);
    expect(capturedEmit!('onRate', ew.toBytes()), isTrue);
    expect(capturedEmit!('onReset'), isTrue);
    expect(c.dispatched, hasLength(2));
    expect(c.dispatched[0].name, 'onRate');
    final evReader = BinReader(c.dispatched[0].data!);
    final fields = <String, Object>{};
    evReader.readMapScope((count) {
      for (var i = 0; i < count; i++) {
        final key = evReader.readMapKey();
        fields[key] = key == 'source' ? evReader.readStr() : evReader.readI64();
      }
    });
    expect(fields, {'rating': 5, 'previousRating': 4, 'source': 'flutter'});
    expect(c.dispatched[1].name, 'onReset');
    expect(c.dispatched[1].data, isNull);
  });
}

import 'package:flutter/widgets.dart';

/// Let the bar scroll in compact windows while keeping the canvas visible.
Widget connectionPane({required Widget bar, required Widget canvas}) => LayoutBuilder(
  builder: (context, size) => Column(children: [
    ConstrainedBox(constraints: BoxConstraints(maxHeight: size.maxHeight / 2),
        child: SingleChildScrollView(primary: false, child: bar)),
    Expanded(child: canvas),
  ]),
);

/// Two connection parameters and a single action, shared by pairing and the local library host.
class ConnectionBar extends StatefulWidget {
  const ConnectionBar({super.key, required this.initial, required this.labels, required this.readOnly,
    this.obscureSecond = false, required this.connected, required this.action, required this.onSubmit,
    required this.status, this.error});

  final (String, String) initial, labels;
  final (bool, bool) readOnly;
  final bool obscureSecond, connected;
  final String action, status;
  final String? error;
  final void Function(String, String) onSubmit;

  @override
  State<ConnectionBar> createState() => _ConnectionBarState();
}

class _ConnectionBarState extends State<ConnectionBar> {
  late final _first = TextEditingController(text: widget.initial.$1);
  late final _second = TextEditingController(text: widget.initial.$2);
  final _firstFocus = FocusNode(), _secondFocus = FocusNode(), _actionFocus = FocusNode();
  bool _highlight = false;

  @override
  void dispose() {
    _first.dispose();
    _second.dispose();
    _firstFocus.dispose();
    _secondFocus.dispose();
    _actionFocus.dispose();
    super.dispose();
  }

  void _submit() {
    _actionFocus.requestFocus();
    widget.onSubmit(_first.text.trim(), _second.text.trim());
  }

  @override
  Widget build(BuildContext context) {
    final dark = MediaQuery.platformBrightnessOf(context) == Brightness.dark;
    final ink = dark ? const Color(0xFFF1F5F9) : const Color(0xFF162338);
    final muted = dark ? const Color(0xFFB5C4D8) : const Color(0xFF475569);
    final error = dark ? const Color(0xFFFFABA6) : const Color(0xFFB42318);
    final style = TextStyle(inherit: false, color: ink, fontSize: 14, height: 1.3);
    final radius = BorderRadius.circular(8);
    const accent = Color(0xFF175CD3), white = Color(0xFFFFFFFF);

    Widget field(String label, TextEditingController text, FocusNode focus, bool locked, {bool secret = false}) =>
        Semantics(label: label, enabled: !locked, child: ExcludeFocus(excluding: locked, child: GestureDetector(
          onTap: locked ? null : focus.requestFocus, behavior: HitTestBehavior.opaque,
          child: Container(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
            decoration: BoxDecoration(color: dark ? const Color(0xFF172338) : white, borderRadius: radius,
                border: Border.all(color: dark ? const Color(0xFF51617B) : const Color(0xFFC1CDDE))),
            child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
              ExcludeSemantics(child: Text(label, maxLines: 1, overflow: TextOverflow.ellipsis,
                  style: style.copyWith(color: muted, fontSize: 12, fontWeight: FontWeight.w600))),
              EditableText(controller: text, focusNode: focus, readOnly: locked, obscureText: secret,
                  style: style, cursorColor: ink, backgroundCursorColor: muted, selectionColor: const Color(0x553B82F6),
                  textDirection: TextDirection.ltr, autocorrect: false, enableSuggestions: false,
                  onSubmitted: locked ? null : (_) => focus == _firstFocus ? _secondFocus.requestFocus() : _submit()),
            ]),
          ),
        )));

    final button = Semantics(button: true, child: FocusableActionDetector(
      focusNode: _actionFocus, mouseCursor: SystemMouseCursors.click,
      onShowFocusHighlight: (value) => setState(() => _highlight = value),
      actions: {ActivateIntent: CallbackAction<ActivateIntent>(onInvoke: (_) => _submit())},
      child: GestureDetector(onTap: _submit, child: Container(
        alignment: Alignment.center, constraints: const BoxConstraints(minWidth: 48, minHeight: 48),
        padding: const EdgeInsets.symmetric(horizontal: 10),
        decoration: BoxDecoration(color: _highlight ? const Color(0xFF103A88) : accent, borderRadius: radius),
        child: Text(widget.action, style: style.copyWith(color: white, fontWeight: FontWeight.w600)),
      )),
    ));
    final first = field(widget.labels.$1, _first, _firstFocus, widget.readOnly.$1);
    final second = field(widget.labels.$2, _second, _secondFocus, widget.readOnly.$2, secret: widget.obscureSecond);
    const gap = SizedBox(width: 8, height: 8);
    return ColoredBox(color: dark ? const Color(0xFF0F172A) : const Color(0xFFF3F6FB), child: SafeArea(
      bottom: false, minimum: const EdgeInsets.all(10),
      child: LayoutBuilder(builder: (context, size) {
        final em = MediaQuery.textScalerOf(context).scale(14);
        return Column(mainAxisSize: MainAxisSize.min, children: [
          if (size.maxWidth >= 36 * em)
            Row(children: [Expanded(flex: 2, child: first), gap, Expanded(child: second), gap, button])
          else ...[
            first, gap,
            if (size.maxWidth >= 18 * em) Row(children: [Expanded(child: second), gap, button])
            else ...[second, gap, button],
          ],
          gap,
          Row(children: [
            Container(width: 8, height: 8, decoration: BoxDecoration(shape: BoxShape.circle,
                color: widget.error != null ? error : widget.connected ? const Color(0xFF16A36D) : muted)),
            gap,
            Expanded(child: Semantics(liveRegion: widget.error != null, child: Text(widget.error ?? widget.status,
                style: style.copyWith(fontSize: 12, color: widget.error == null ? muted : error),
                maxLines: widget.error == null ? 1 : null, overflow: widget.error == null ? TextOverflow.ellipsis : TextOverflow.clip))),
          ]),
        ]);
      }),
    ));
  }
}

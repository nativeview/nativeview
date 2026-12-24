/// One laid-out node: its [parent]'s position in the list (-1: none), its right edge, and whether it
/// scrolls sideways.
typedef LaidOutNode = ({int parent, double right, bool scrollsSideways});

/// The rightmost edge anything of [nodes] (parents first) is shown at. Content of a container that
/// scrolls sideways may be wider than it, since the user can reach it; everywhere else, also inside
/// one that scrolls only up and down, content past the viewport is a layout error and counts.
double shownRight(List<LaidOutNode> nodes) {
  final clips = <double>[];
  var shown = 0.0;
  for (final n in nodes) {
    final clip = n.parent < 0 ? double.infinity : clips[n.parent];
    final right = n.right < clip ? n.right : clip;
    shown = right > shown ? right : shown;
    clips.add(n.scrollsSideways ? right : clip);
  }
  return shown;
}

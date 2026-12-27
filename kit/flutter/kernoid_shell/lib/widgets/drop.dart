// SPDX-License-Identifier: MIT
import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:kernoid_ui/ui.dart';

/// What the system says of files dragged over the app's window – macOS, Windows and Linux; elsewhere nothing.
class _Drops {
  _Drops._() {
    channel.setMethodCallHandler(_heard);
  }

  static const channel = MethodChannel('dev.kernoid.kernoid_shell/drop');
  static final instance = _Drops._();

  final targets = <_KFileDropState>{};

  Future<void> _heard(MethodCall call) async {
    final arguments = call.arguments as Map<Object?, Object?>? ?? const {};
    // One of them may be gone after what another did.
    for (final target in targets.toList()) {
      if (!target.mounted) continue;
      switch (call.method) {
        case 'over':
          target._over(_place(arguments));
        case 'left':
          target._over(null);
        case 'dropped':
          // The system's side removes files that were made for this drop when it hears that this is over.
          await target._dropped(_place(arguments), (arguments['paths'] as List<Object?>? ?? const []).cast<String>());
      }
    }
  }

  static Offset _place(Map<Object?, Object?> arguments) =>
      Offset((arguments['x']! as num).toDouble(), (arguments['y']! as num).toDouble());
}

/// Takes files and folders that a person drags here from the system's file manager – or from a program that makes them
/// only when they are dropped, as Mail does on macOS. On phones it is its [child] alone.
///
/// While something lies on top – a dialog, another page – it hears nothing.
class KFileDrop extends StatefulWidget {
  const KFileDrop({super.key, required this.child, required this.onDrop, this.onHover, this.enabled = true});

  final Widget child;

  /// The paths of what was dropped, at least one. Files that a program made only for the drop are there until the
  /// future it returns ends: return one that ends when they were read.
  final FutureOr<void> Function(List<String> paths) onDrop;

  /// Whether files are held over it now; false before [onDrop], too.
  final ValueChanged<bool>? onHover;
  final bool enabled;

  @override
  State<KFileDrop> createState() => _KFileDropState();
}

class _KFileDropState extends State<KFileDrop> {
  bool _hovered = false;

  @override
  void initState() {
    super.initState();
    if (Platform.isMacOS || Platform.isWindows || Platform.isLinux) _Drops.instance.targets.add(this);
  }

  @override
  void dispose() {
    _Drops.instance.targets.remove(this);
    super.dispose();
  }

  @override
  void didUpdateWidget(KFileDrop old) {
    super.didUpdateWidget(old);
    // Not while it is being built: whoever hears it will want to build again.
    if (!widget.enabled && _hovered) WidgetsBinding.instance.addPostFrameCallback((_) => _over(null));
  }

  /// Whether a place in the window, in pixels of the screen, is on this widget.
  bool _isHere(Offset place) {
    if (!widget.enabled || !(ModalRoute.of(context)?.isCurrent ?? true)) return false;
    final box = context.findRenderObject();
    if (box is! RenderBox || !box.hasSize) return false;
    return (Offset.zero & box.size).contains(box.globalToLocal(place / View.of(context).devicePixelRatio));
  }

  void _over(Offset? place) {
    if (!mounted) return;
    final hovered = place != null && _isHere(place);
    if (hovered == _hovered) return;
    _hovered = hovered;
    widget.onHover?.call(hovered);
  }

  Future<void> _dropped(Offset place, List<String> paths) async {
    final here = _isHere(place);
    _over(null);
    if (here && paths.isNotEmpty) await widget.onDrop(paths);
  }

  @override
  Widget build(BuildContext context) => widget.child;
}

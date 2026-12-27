// SPDX-License-Identifier: MIT
import 'dart:async';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:kernoid_bridge/kernoid_bridge.dart';
import 'package:kernoid_shell/app/window.dart';

/// The app's icon in the menu bar (macOS) or the notification area (Windows, Linux) while folders are kept in step:
/// closing the window hides it, the icon opens it again, syncs at once or quits. Its picture is the app's
/// `assets/tray/tray.png`.
class Tray {
  Tray({required this.labels, required this.onSync});

  /// Open, sync now, quit – in the app's language.
  final ({String open, String sync, String quit}) labels;
  final VoidCallback onSync;

  static bool get available => Platform.isMacOS || Platform.isWindows || Platform.isLinux;

  TrayIcon? _icon;
  StreamSubscription<String>? _choices;

  /// [start] and [stop] one after the other, in the order they were asked for.
  Future<void> _last = Future.value();
  Future<void> _next(Future<void> Function() step) {
    final done = _last.then((_) => step());
    // What fails is told to whoever asked, and does not keep the next from its turn.
    _last = done.then((_) {}, onError: (_) {});
    return done;
  }

  /// Shows the icon. Where there can be none – on Linux without a session bus –, closing the window ends the app as ever.
  Future<void> start() => _next(() async {
    if (!available || _icon != null) return;
    final TrayIcon icon;
    try {
      icon = await TrayIcon.start(
        name: 'kernoid',
        tooltip: 'kernoid',
        images: await trayImages(await rootBundle.load('assets/tray/tray.png')),
        entries: [
          TrayEntry(id: 'open', label: labels.open),
          TrayEntry(id: 'sync', label: labels.sync),
          const TrayEntry(label: ''),
          TrayEntry(id: 'quit', label: labels.quit),
        ],
      );
    } on KernoidError catch (e) {
      debugPrint('no icon in the menu bar: ${e.message}');
      return;
    }
    _icon = icon;
    _choices = icon.chosen().listen(_chosen);
    await AppWindow.hideOnClose(true, reachable: icon.visible);
  });

  Future<void> stop() => _next(() async {
    final icon = _icon;
    if (icon == null) return;
    _icon = null;
    await AppWindow.hideOnClose(false);
    await icon.remove();
    // Not waited for: the stream ends once the icon is gone.
    _choices?.cancel().ignore();
  });

  void _chosen(String entry) {
    switch (entry) {
      case 'open':
        AppWindow.show();
      case 'sync':
        onSync();
      case 'quit':
        // The icon first: Windows would leave it there until the pointer comes by.
        stop().whenComplete(AppWindow.quit);
    }
  }
}

/// The picture in the sizes menu bars and notification areas take, as pixels.
@visibleForTesting
Future<List<TrayImage>> trayImages(ByteData png) async {
  final images = <TrayImage>[];
  for (final size in const [16, 24, 32]) {
    final codec = await ui.instantiateImageCodec(Uint8List.sublistView(png), targetWidth: size, targetHeight: size);
    final image = (await codec.getNextFrame()).image;
    final pixels = await image.toByteData(format: ui.ImageByteFormat.rawStraightRgba);
    images.add(TrayImage(width: size, height: size, rgba: Uint8List.sublistView(pixels!)));
    image.dispose();
    codec.dispose();
  }
  return images;
}

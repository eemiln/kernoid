// SPDX-License-Identifier: MIT
import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_bridge/kernoid_bridge.dart';
// ignore: implementation_imports
import 'package:kernoid_bridge/src/rust/frb_generated.dart' show RustLib, RustLibApi;
import 'package:kernoid_files/tray.dart';

final _said = <String>[];

class _Icon implements TrayIcon {
  final chosenEntries = StreamController<String>();

  @override
  Stream<String> chosen() => chosenEntries.stream;
  @override
  bool visible() => true;
  @override
  Future<void> remove() async => _said.add('removed');

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

class _Api implements RustLibApi {
  _Icon? icon;
  bool refuses = false;

  @override
  Future<TrayIcon> crateApiTrayTrayIconStart({
    required String name,
    required String tooltip,
    required List<TrayImage> images,
    required List<TrayEntry> entries,
  }) async {
    if (refuses) throw const KernoidError(unauthorized: false, message: 'no session bus');
    _said.add('shown ${images.map((i) => i.width)} ${entries.map((e) => '${e.id}: ${e.label}')}');
    return icon = _Icon();
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

/// Red, half transparent.
Future<ByteData> _png() async {
  final recorder = ui.PictureRecorder();
  ui.Canvas(recorder).drawPaint(ui.Paint()..color = const ui.Color(0x80FF0000));
  final image = await recorder.endRecording().toImage(32, 32);
  return (await image.toByteData(format: ui.ImageByteFormat.png))!;
}

void main() {
  final messenger = TestWidgetsFlutterBinding.ensureInitialized().defaultBinaryMessenger;
  final api = _Api();
  late ByteData png;
  setUpAll(() async {
    RustLib.initMock(api: api);
    png = await _png();
  });
  setUp(() {
    _said.clear();
    api.refuses = false;
    messenger.setMockMessageHandler('flutter/assets', (_) async => png);
    messenger.setMockMethodCallHandler(const MethodChannel('dev.kernoid.kernoid_shell/window'), (call) async {
      _said.add([call.method, ?call.arguments].join(' '));
      return null;
    });
  });

  Tray tray() => Tray(labels: (open: 'Open', sync: 'Sync now', quit: 'Quit'), onSync: () => _said.add('synced'));
  const shown = 'shown (16, 24, 32) (open: Open, sync: Sync now, null: , quit: Quit)';

  test('the picture as pixels, alpha not multiplied in', () async {
    final images = await trayImages(png);
    for (final image in images) {
      expect(image.rgba, hasLength(image.width * image.height * 4));
      expect(image.rgba.sublist(0, 4), [255, 0, 0, 128]);
    }
  });

  test('the entries open the window, sync and quit – the icon goes first', () async {
    // The tests' binding answers an app that ends itself with an error.
    await runZonedGuarded(tray().start, (error, _) {
      _said.add('$error'.contains('exit request') ? 'ended' : '$error');
    });
    for (final entry in ['open', 'sync', 'quit']) {
      api.icon!.chosenEntries.add(entry);
    }
    await pumpEventQueue();
    final calls = _said.where((said) => !said.startsWith('hideOnClose')).toList();
    expect(calls, [shown, 'front', 'synced', 'removed', 'ended']);
  });

  test('started and stopped at once, no icon stays', () async {
    final icon = tray();
    unawaited(icon.start());
    await icon.stop();
    await icon.stop();
    expect(_said.where((said) => !said.startsWith('hideOnClose')), [shown, 'removed']);
  });

  test('a start that failed keeps no later one from its turn', () async {
    messenger.setMockMessageHandler('flutter/assets', (_) async => null);
    final icon = tray();
    await expectLater(icon.start(), throwsA(isA<FlutterError>()));
    messenger.setMockMessageHandler('flutter/assets', (_) async => png);
    await icon.start();
    expect(_said.first, shown);
    await icon.stop();
  });

  test('without an icon the window closes as ever', () async {
    api.refuses = true;
    final icon = tray();
    await icon.start();
    expect(_said, isEmpty);
    api.refuses = false;
    await icon.start();
    expect(_said.first, shown);
    await icon.stop();
  });
}

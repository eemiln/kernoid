// SPDX-License-Identifier: MIT
import 'dart:ui' show AppExitResponse;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_shell/app/window.dart';

void main() {
  final messenger = TestWidgetsFlutterBinding.ensureInitialized().defaultBinaryMessenger;
  const channel = MethodChannel('dev.kernoid.kernoid_shell/window');
  tearDown(() {
    debugDefaultTargetPlatformOverride = null;
    messenger.setMockMethodCallHandler(channel, null);
  });

  test('the window is brought to the front where the browser lies over it', () async {
    final asked = <String>[];
    for (final system in TargetPlatform.values) {
      debugDefaultTargetPlatformOverride = system;
      messenger.setMockMethodCallHandler(channel, (call) async {
        asked.add('${system.name}: ${call.method}');
        return null;
      });
      await bringToFront();
    }
    expect(asked, unorderedEquals(['linux: front', 'windows: front']));
  });

  test('a system that cannot do it does not fail the login', () async {
    debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    await bringToFront();
    messenger.setMockMethodCallHandler(channel, (_) async => throw PlatformException(code: 'no'));
    await bringToFront();
  });

  group('closing the window', () {
    late List<String> asked;
    setUp(() {
      asked = [];
      messenger.setMockMethodCallHandler(channel, (call) async {
        asked.add([call.method, ?call.arguments].join(' '));
        return null;
      });
    });

    test('hides it natively on macOS and Windows, where the app itself may still be ended', () async {
      for (final system in [TargetPlatform.macOS, TargetPlatform.windows]) {
        debugDefaultTargetPlatformOverride = system;
        await AppWindow.hideOnClose(true);
        expect(await WidgetsBinding.instance.handleRequestAppExit(), AppExitResponse.exit);
        await AppWindow.show();
        await AppWindow.hideOnClose(false);
      }
      const each = ['hideOnClose true', 'front', 'hideOnClose false'];
      expect(asked, [...each, ...each]);
    });

    test('hides it on Linux when Flutter asks whether to end, or minimises it without an icon', () async {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      var icon = true;
      Future<AppExitResponse> close() => WidgetsBinding.instance.handleRequestAppExit();
      await AppWindow.hideOnClose(true, reachable: () => icon);
      expect(await close(), AppExitResponse.cancel);
      icon = false;
      expect(await close(), AppExitResponse.cancel);
      expect(asked, ['hide', 'minimise']);
      // Asked for twice, it is still off after once.
      await AppWindow.hideOnClose(true, reachable: () => icon);
      await AppWindow.hideOnClose(false);
      expect(await close(), AppExitResponse.exit);
      expect(asked, hasLength(2));
    });

    test('the app ends all the same when it says so', () async {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      await AppWindow.hideOnClose(true);
      // What the tests' binding answers an app that ends itself.
      await expectLater(AppWindow.quit(), throwsA(isA<FlutterError>()));
      await AppWindow.hideOnClose(false);
      expect(asked, isEmpty);
    });
  });
}

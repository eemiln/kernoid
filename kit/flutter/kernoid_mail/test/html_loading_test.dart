// SPDX-License-Identifier: MIT
// How much a mail may load from the internet at once and in all, and that it ends with the mail.
import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter_localizations/flutter_localizations.dart' show GlobalWidgetsLocalizations;
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_l10n/l10n/app_localizations.dart';
import 'package:kernoid_mail/html/pictures.dart';
import 'package:kernoid_mail/html/remote.dart';
import 'package:kernoid_mail/html_body.dart';
import 'package:kernoid_ui/ui.dart' show KApp, KThemeMode, KScaffold;

/// Clients whose servers never answer; tells how many are open.
class _Silent extends HttpOverrides {
  final clients = <_SilentClient>[];
  Iterable<_SilentClient> get open => clients.where((client) => !client.closed);

  @override
  HttpClient createHttpClient(SecurityContext? context) {
    final client = _SilentClient();
    clients.add(client);
    return client;
  }
}

class _SilentClient implements HttpClient {
  bool closed = false;
  final _answer = Completer<HttpClientRequest>();

  @override
  Future<HttpClientRequest> getUrl(Uri url) => _answer.future;

  @override
  void close({bool force = false}) {
    if (closed) return;
    closed = true;
    _answer.completeError(const HttpException('closed'));
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => null;
}

Widget _app(Widget child) => KApp(
  mode: KThemeMode.light,
  onGenerateTitle: (_) => 'kernoid',
  localizationsDelegates: const [AppLocalizations.delegate, GlobalWidgetsLocalizations.delegate],
  supportedLocales: const [Locale('en')],
  home: KScaffold(body: SingleChildScrollView(child: child)),
);

void main() {
  testWidgets('a mail of many pictures loads a few at a time, and none once it is closed', (tester) async {
    final silent = _Silent();
    final before = HttpOverrides.current;
    HttpOverrides.global = silent;
    addTearDown(() => HttpOverrides.global = before);
    final html = [for (var i = 0; i < 3000; i++) '<img width=9 height=9 src="https://a$i.example/x">'].join();
    await tester.pumpWidget(_app(HtmlBody(html: html)));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('load-images')));
    for (var i = 0; i < 5; i++) {
      await tester.pump(const Duration(milliseconds: 20));
    }
    expect(silent.open.length, inInclusiveRange(1, 6));

    // One that fails makes room for the next.
    final first = silent.clients.first..close();
    await tester.pump(const Duration(milliseconds: 20));
    expect(first.closed, isTrue);
    expect(silent.open.length, inInclusiveRange(1, 6));

    final begun = silent.clients.length;
    expect(begun, lessThanOrEqualTo(7));
    await tester.pumpWidget(_app(const SizedBox()));
    await tester.pump(const Duration(seconds: 1));
    expect(silent.open, isEmpty);
    expect(silent.clients, hasLength(begun));
  });

  testWidgets('a picture within the mail does not wait for servers that never answer', (tester) async {
    const pixel = 'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7';
    var shown = false;
    await tester.runAsync(() async {
      final room = PictureRoom(fetch: (uri, {required read, required stop}) => Completer<Uint8List>().future);
      void show(MailPicture picture, void Function() then) => picture
          .resolve(ImageConfiguration.empty)
          .addListener(
            ImageStreamListener((image, _) {
              image.dispose();
              then();
            }),
          );
      for (var i = 0; i < 20; i++) {
        show(RemotePicture(Uri.parse('https://a$i.example/x'), room), () {});
      }
      show(DataPicture.of(pixel, room)!, () => shown = true);
      for (var i = 0; i < 40 && !shown; i++) {
        await Future<void>.delayed(const Duration(milliseconds: 50));
      }
    });
    expect(shown, isTrue);
  });

  testWidgets('a server that is not there gives its place away after a few seconds', (tester) async {
    final silent = _Silent();
    final before = HttpOverrides.current;
    HttpOverrides.global = silent;
    addTearDown(() => HttpOverrides.global = before);
    final html = [for (var i = 0; i < 20; i++) '<img width=9 height=9 src="https://a$i.example/x">'].join();
    await tester.pumpWidget(_app(HtmlBody(html: html)));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('load-images')));
    await tester.pump(const Duration(milliseconds: 20));
    expect(silent.clients, hasLength(maxPicturesAtOnce));
    await tester.pump(const Duration(seconds: 7));
    await tester.pump(const Duration(milliseconds: 20));
    expect(silent.clients, hasLength(2 * maxPicturesAtOnce));
    expect(silent.open, hasLength(maxPicturesAtOnce));
    await tester.pumpWidget(_app(const SizedBox()));
    await tester.pump(const Duration(seconds: 40));
  });

  test('all the pictures of a mail together load no more than they may', () async {
    const each = 9 * 1024 * 1024;
    final room = PictureRoom(
      fetch: (uri, {required read, required stop}) => followPicture(
        uri,
        read: read,
        (_) async => (status: 200, location: null, body: Stream.value(Uint8List(each))),
      ),
    );
    var loaded = 0;
    for (var i = 0; i < 20; i++) {
      try {
        loaded += (await room.load(Uri.parse('https://x.example/$i'))).length;
      } on PictureTooLarge {
        // What was not shown was not loaded any further, either.
      }
    }
    expect(loaded, maxMailBytes ~/ each * each);
  });

  test('nor more pictures than it may; one that is asked for again is no other', () async {
    var asked = 0;
    final room = PictureRoom(
      fetch: (uri, {required read, required stop}) async {
        asked++;
        return Uint8List(1);
      },
    );
    for (var i = 0; i < maxMailPictures; i++) {
      await room.load(Uri.parse('https://x.example/$i'));
    }
    expect(() => room.load(Uri.parse('https://x.example/more')), throwsA(isA<PictureTooLarge>()));
    await room.load(Uri.parse('https://x.example/0'));
    expect(asked, maxMailPictures + 1);
  });

  test('a picture on its way ends with the mail, also while its name is looked up', () async {
    HttpOverrides.global = _Silent();
    addTearDown(() => HttpOverrides.global = null);
    final room = PictureRoom();
    final picture = room.load(Uri.parse('https://x.example/a'));
    final ended = expectLater(picture, throwsA(anything));
    room.close();
    await ended.timeout(const Duration(seconds: 2));
    await expectLater(room.inPlace(() async => fail('begun')), throwsA(isA<PictureRefused>()));
  });
}

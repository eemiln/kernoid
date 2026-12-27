// SPDX-License-Identifier: MIT
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_localizations/flutter_localizations.dart' show GlobalWidgetsLocalizations;
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_l10n/l10n/app_localizations.dart';
import 'package:kernoid_mail/html/link.dart';
import 'package:kernoid_mail/html/pictures.dart';
import 'package:kernoid_mail/html/reader.dart';
import 'package:kernoid_mail/html/remote.dart';
import 'package:kernoid_mail/html/view.dart' show remotePicture;
import 'package:kernoid_mail/html_body.dart';
import 'package:kernoid_ui/ui.dart';

Answer _answer(int status, {String? location, List<List<int>> body = const []}) =>
    (status: status, location: location, body: Stream.fromIterable(body));

void main() {
  test('addresses of the device and its network are not the internet', () {
    for (final inside in [
      '127.0.0.1', '10.1.2.3', '172.16.0.1', '172.31.255.255', '192.168.178.1', '169.254.169.254', '100.64.0.1', //
      '0.0.0.0', '224.0.0.1', '255.255.255.255', '198.18.0.1', '::1', '::', 'fe80::1', 'fd00::1', 'ff02::1',
      '::ffff:192.168.0.1', '64:ff9b::a00:1', '2002:c0a8:1::1', '2001:db8::1', '2001::1',
    ]) {
      expect(isPublic(InternetAddress(inside)), isFalse, reason: inside);
    }
    for (final outside in [
      '1.1.1.1', '172.15.0.1', '172.32.0.1', '100.128.0.1', '192.0.1.1', '2606:4700::1111', '2001:4860:4860::8888', //
      '64:ff9b::101:101', '::ffff:1.1.1.1',
    ]) {
      expect(isPublic(InternetAddress(outside)), isTrue, reason: outside);
    }
  });

  test('a picture is asked for only on the internet and over TLS, also where it was moved to', () async {
    const refused = [
      'http://x.example/a.png',
      'https://127.0.0.1/a',
      'https://[::1]/a',
      'https://192.168.0.1/a',
      'https://router/a', //
      'https://nas.local/a', 'https://localhost/a', 'https://x.localhost./a', 'https://user@x.example/a', 'file:///a',
    ];
    for (final address in refused) {
      final asked = <Uri>[];
      Future<Answer> ask(Uri uri) async {
        asked.add(uri);
        return asked.length == 1 && uri.path == '/start' ? _answer(302, location: address) : _answer(200);
      }

      await expectLater(followPicture(Uri.parse(address), ask), throwsA(isA<PictureRefused>()), reason: address);
      expect(asked, isEmpty, reason: address);
      final start = Uri.parse('https://x.example/start');
      await expectLater(followPicture(start, ask), throwsA(isA<PictureRefused>()), reason: address);
      expect(asked, [start], reason: address);
    }
  });

  test('a picture that was moved is found, but not for ever', () async {
    final start = Uri.parse('https://x.example/a/b.png');
    final bytes = await followPicture(
      start,
      (uri) async => uri == start ? _answer(301, location: '../c.png') : _answer(200, body: [uri.path.codeUnits]),
    );
    expect(String.fromCharCodes(bytes), '/c.png');
    await expectLater(
      followPicture(start, (uri) async => _answer(302, location: '$uri')),
      throwsA(isA<PictureRefused>()),
    );
    await expectLater(followPicture(start, (_) async => _answer(404)), throwsA(isA<HttpException>()));
  });

  test('a picture without end is not read to it', () async {
    var sent = 0;
    Stream<List<int>> endless() async* {
      while (true) {
        sent++;
        yield Uint8List(1024 * 1024);
      }
    }

    await expectLater(
      followPicture(Uri.parse('https://x.example/a'), (_) async => (status: 200, location: null, body: endless())),
      throwsA(isA<PictureTooLarge>()),
    );
    expect(sent, lessThan(maxPictureBytes ~/ (1024 * 1024) + 3));
  });

  test('a name that means an address of the network is not connected to', () async {
    final server = await ServerSocket.bind(InternetAddress.loopbackIPv4, 0);
    var connections = 0;
    server.listen((socket) {
      connections++;
      socket.destroy();
    });
    addTearDown(server.close);
    final before = HttpOverrides.current;
    HttpOverrides.global = null;
    addTearDown(() => HttpOverrides.global = before);
    for (final addresses in [
      ['127.0.0.1'],
      ['1.1.1.1', '127.0.0.1'],
      <String>[],
    ]) {
      final client = pictureClient(lookup: (_) async => addresses.map(InternetAddress.new).toList());
      await expectLater(client.getUrl(Uri.parse('https://x.example:${server.port}/a')), throwsA(isA<PictureRefused>()));
      client.close(force: true);
    }
    expect(connections, 0);
  });

  test('a picture named with http is asked for with https', () {
    String? of(String source) =>
        switch (remotePicture(readHtml('<img src="$source">').children.single as HtmlElement)) {
          final uri? => '$uri',
          null => null,
        };
    expect(of('http://x.example/a.png?b=c'), 'https://x.example/a.png?b=c');
    expect(of('http://x.example:8080/a.png'), 'https://x.example:8080/a.png');
    expect(of('//x.example/a.png'), 'https://x.example/a.png');
  });

  test('names in other scripts are read (RFC 3492, 7.1)', () {
    expect(decodePunycode('bcher-kva'), 'bücher');
    expect(decodePunycode('ihqwcrb4cv8a8dqg056pqjye'), '他们为什么不说中文');
    expect(decodePunycode('4dbcagdahymbxekheh6e0a7fei0b'), 'למההםפשוטלאמדבריםעברית');
    for (final text in ['bcher-kva', 'ihqwcrb4cv8a8dqg056pqjye', '4dbcagdahymbxekheh6e0a7fei0b', 'i-7iq', 'ls8h']) {
      expect(encodePunycode(decodePunycode(text)!), text);
    }
    for (final none in ['!', '99999999999', 'a-é']) {
      expect(() => decodePunycode(none), returnsNormally, reason: none);
      expect(decodePunycode(none), isNull, reason: none);
    }
  });

  group('the dialog of a link', () {
    Future<void> open(WidgetTester tester, String url) async {
      await tester.pumpWidget(
        KApp(
          mode: KThemeMode.light,
          onGenerateTitle: (_) => 'kernoid',
          localizationsDelegates: const [AppLocalizations.delegate, GlobalWidgetsLocalizations.delegate],
          supportedLocales: AppLocalizations.supportedLocales,
          home: KScaffold(
            body: HtmlBody(key: UniqueKey(), html: '<a href="$url">go</a>'),
          ),
        ),
      );
      await tester.pump();
      await tester.tapOnText(find.textRange.ofSubstring('go'));
      await tester.pumpAndSettle();
    }

    String host(WidgetTester tester) => tester.widget<Text>(find.byKey(const ValueKey('link-host'))).data!;
    final user = find.byKey(const ValueKey('link-user'));
    final international = find.byKey(const ValueKey('link-international'));

    testWidgets('names the site by itself', (tester) async {
      await open(tester, 'https://Example.org/https://bank.example/');
      expect(host(tester), 'example.org');
      expect(user, findsNothing);
      expect(international, findsNothing);
    });

    testWidgets('warns of what stands before an @', (tester) async {
      await open(tester, 'https://bank.example%2Flogin@evil.example/x');
      expect(host(tester), 'evil.example');
      expect(user, findsOneWidget);
    });

    for (final url in ['https://b\u0430nk.example/', 'https://xn--bnk-6cd.example/']) {
      testWidgets('warns of letters that look like others: $url', (tester) async {
        await open(tester, url);
        expect(host(tester), 'b\u0430nk.example');
        expect(international, findsOneWidget);
      });
    }

    for (final (name, host) in [
      ('a slash', 'bank.example%2Flogin.evil.example'),
      ('an @', 'bank.example%40evil.example'),
      ('a space', 'bank.example%20evil.example'),
      ('a wide space', 'bank.example\u3000evil.example'),
      ('a break', 'bank.example%0Aevil.example'),
      ('a control character', 'bank%C2%85.example'),
      ('one that turns the direction', '\u202Eelpmaxe.knab.example'),
      ('one that is not seen', 'ba\u200Bnk.example'),
      ('a blank letter', 'bank.example\u3164.evil.example'),
      ('a sign like a slash', 'bank.example\u2215login.evil.example'),
      ('a sign like an @', 'bank.example\uFF20evil.example'),
      ('a colon', 'bank.example%3A443.evil.example'),
      ('a percent sign', 'bank.example%252Fevil.example'),
      ('a dot of Catalan between other letters', 'bank\u00B7example.evil.example'),
      ('a dot of Japanese in no Japanese', 'bank\u30FBexample.evil.example'),
      ('a joiner between letters that do not join', 'ba\u200Dnk.example'),
      ('a sign that stands for letters', 'bank\u2122.evil.example'),
      ('a sign of a picture before nothing', 'bank\uFE0F.evil.example'),
      ('nothing that can be read', 'bank%FF.example'),
    ]) {
      testWidgets('does not come up for a site with $name in its name', (tester) async {
        await open(tester, 'https://$host/x');
        expect(find.byKey(const ValueKey('open-link')), findsNothing);
        expect(find.byKey(const ValueKey('link-host')), findsNothing);
        expect(find.textContaining('evil', findRichText: true), findsNothing);
        expect(find.text('This link leads to no valid address and is not opened.'), findsOneWidget);
        await tester.pumpAndSettle(const Duration(seconds: 5));
      });
    }

    for (final (host_, shown) in [
      ('m\u00FCnchen.example', 'm\u00FCnchen.example'),
      ('xn--mnchen-3ya.example', 'm\u00FCnchen.example'),
      ('a_b-c.example', 'a_b-c.example'),
      ('192.0.2.1', '192.0.2.1'),
      ('[2001:db8::1]', '2001:db8::1'),
      ('\u0939\u093F\u0928\u094D\u0926\u0940.example', '\u0939\u093F\u0928\u094D\u0926\u0940.example'),
      // A heart: not shown as one, but it leads where it says.
      ('xn--qei.example', 'xn--qei.example'),
      ('\u2764.example', 'xn--qei.example'),
      ('\u2764\uFE0F.example', 'xn--qei.example'),
      ('I\u2764.example', 'xn--i-7iq.example'),
      ('col\u00B7legi.example', 'col\u00B7legi.example'),
      ('\u30A2\u30FB\u30A4.example', '\u30A2\u30FB\u30A4.example'),
      ('\u0915\u094D\u200D\u0937.example', '\u0915\u094D\u200D\u0937.example'),
      // Whether the letters around it join, so that it is seen, is not known here.
      ('\u0646\u0627\u0645\u0647\u200C\u0627\u06CC.example', 'xn--mgba3gch31f060k.example'),
    ]) {
      testWidgets('comes up for $host_', (tester) async {
        await open(tester, 'https://$host_/x');
        expect(host(tester), shown);
        // What opens is what is shown.
        if (shown.startsWith('xn--')) expect(find.textContaining('https://$shown/x'), findsOneWidget);
      });
    }

    testWidgets('fits a very long address', (tester) async {
      await open(tester, 'https://example.org/${'a' * 9000}');
      expect(tester.takeException(), isNull);
      expect(find.byKey(const ValueKey('open-link')).hitTestable(), findsOneWidget);
    });
  });
}

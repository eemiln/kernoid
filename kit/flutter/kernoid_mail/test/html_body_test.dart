// SPDX-License-Identifier: MIT
import 'dart:io';

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_localizations/flutter_localizations.dart' show GlobalWidgetsLocalizations;
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_l10n/l10n/app_localizations.dart';
import 'package:kernoid_ui/ui.dart' show KApp, KCard, KThemeMode, KScaffold;
import 'package:kernoid_mail/html/pictures.dart';
import 'package:kernoid_mail/html/view.dart';
import 'package:kernoid_mail/html_body.dart';

Widget _app(Widget child) => KApp(
  mode: KThemeMode.dark,
  onGenerateTitle: (_) => 'kernoid',
  localizationsDelegates: const [AppLocalizations.delegate, GlobalWidgetsLocalizations.delegate],
  supportedLocales: AppLocalizations.supportedLocales,
  home: KScaffold(body: SingleChildScrollView(child: child)),
);

/// What the frame takes on both sides together.
const _frame = 26.0;

/// The mail alone, `width` wide within its frame.
Widget _mail(String html, {double width = 400, KThemeMode mode = KThemeMode.light, void Function(String)? onMailto}) =>
    KApp(
      mode: mode,
      onGenerateTitle: (_) => 'kernoid',
      localizationsDelegates: const [AppLocalizations.delegate, GlobalWidgetsLocalizations.delegate],
      supportedLocales: AppLocalizations.supportedLocales,
      home: KScaffold(
        body: Align(
          alignment: Alignment.topLeft,
          child: SingleChildScrollView(
            child: SizedBox(
              width: width + _frame,
              child: HtmlBody(html: html, onMailto: onMailto),
            ),
          ),
        ),
      ),
    );

/// Draws a mail, once the app has its texts.
Future<void> _show(WidgetTester tester, Widget mail) async {
  await tester.pumpWidget(mail);
  await tester.pump();
}

/// Where a piece of text is drawn in the mail.
Rect _at(WidgetTester tester, String text) =>
    tester.getRect(find.text(text, findRichText: true)).shift(-tester.getTopLeft(find.byType(HtmlView)));

/// The colour a piece of text is drawn in.
Color? _colour(WidgetTester tester, String text) {
  Color? found;
  for (final rich in tester.widgetList<RichText>(find.byType(RichText))) {
    rich.text.visitChildren((span) {
      if (span is TextSpan && (span.text ?? '').contains(text)) found = span.style?.color;
      return found == null;
    });
  }
  return found;
}

/// The image widgets drawn and what they would load.
Iterable<ImageProvider> _images(WidgetTester tester) =>
    tester.widgetList<Image>(find.byType(Image)).map((i) => i.image);

void main() {
  testWidgets('what the app says of a mail fits a narrow window', (tester) async {
    for (final html in ['<img src="https://x.example/a.png">', '<p>x' * 20000]) {
      await tester.pumpWidget(
        _app(
          Center(
            child: SizedBox(
              width: 200,
              child: HtmlBody(html: html, onText: () {}),
            ),
          ),
        ),
      );
      await tester.pump();
      expect(tester.takeException(), isNull);
      final said = tester.widget<Text>(find.textContaining(RegExp('until you ask|too large')));
      expect(
        tester.renderObject<RenderParagraph>(find.text(said.data!, findRichText: true)).didExceedMaxLines,
        isFalse,
      );
    }
  });

  testWidgets('a mail stands in a frame: nothing in it looks like a part of the app', (tester) async {
    await tester.pumpWidget(_app(const HtmlBody(html: '<p>in the mail</p><img src="https://x.example/a.png">')));
    await tester.pump();
    final frame = find.ancestor(
      of: find.byType(HtmlView),
      matching: find.descendant(of: find.byType(HtmlBody), matching: find.byType(KCard)),
    );
    expect(frame, findsOneWidget);
    // What the app says of the mail stands outside.
    expect(find.descendant(of: frame, matching: find.byKey(const ValueKey('load-images'))), findsNothing);
    final (outer, inner) = (tester.getRect(frame), tester.getRect(find.byType(HtmlView)));
    expect(outer.deflate(1).contains(inner.topLeft) && outer.deflate(1).contains(inner.bottomRight), isTrue);
  });

  const pixel =
      'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=';
  const html =
      '<p>Hello <b>you</b></p><script>alert(1)</script>'
      '<img src="https://tracker.example/pixel.gif"><img src="file:///etc/passwd"><img src="$pixel">'
      '<a href="https://example.org/real">https://bank.example</a>';

  testWidgets('nothing is loaded from the internet or the device until the user asks', (tester) async {
    await tester.pumpWidget(_app(const HtmlBody(html: html)));
    await tester.pumpAndSettle();
    expect(find.textContaining('Hello', findRichText: true), findsOneWidget);
    expect(find.textContaining('alert', findRichText: true), findsNothing);
    // Only the image inside the message itself.
    expect(_images(tester).single, isA<DataPicture>());

    await tester.tap(find.byKey(const ValueKey('load-images')));
    await tester.pump();
    expect(_images(tester).whereType<RemotePicture>().map((i) => '${i.uri}'), ['https://tracker.example/pixel.gif']);
    expect(_images(tester).whereType<DataPicture>(), hasLength(1));
    expect(_images(tester), hasLength(2));
    expect(find.byKey(const ValueKey('load-images')), findsNothing);
  });

  testWidgets('a link shows where it really goes before it opens', (tester) async {
    await tester.pumpWidget(_app(const HtmlBody(html: html)));
    await tester.pumpAndSettle();
    await tester.tapOnText(find.textRange.ofSubstring('https://bank.example'));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('open-link')), findsOneWidget);
    expect(find.text('https://example.org/real'), findsOneWidget);
    await tester.tap(find.text(AppLocalizations.of(tester.element(find.byType(HtmlBody))).cancel));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('open-link')), findsNothing);
  });

  testWidgets('only addresses of the web are opened, and mail is written in the app', (tester) async {
    final written = <String>[];
    for (final url in ['javascript:alert(1)', 'file:///etc/passwd', '#top', 'tel:1', 'intent://x', '//x', '%zz']) {
      await _show(tester, _mail('<a href="$url">go</a>', onMailto: written.add));
      await tester.tapOnText(find.textRange.ofSubstring('go'));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('open-link')), findsNothing, reason: url);
    }
    await _show(tester, _mail('<a href="MAILTO:kim%40example.org?bcc=x@example.org">go</a>', onMailto: written.add));
    await tester.tapOnText(find.textRange.ofSubstring('go'));
    await tester.pumpAndSettle();
    expect(written, ['kim@example.org']);
  });

  testWidgets('a link around a picture or drawn as a button leads somewhere, too', (tester) async {
    for (final html in [
      '<a href="https://example.org/a"><img src="$pixel" width="50" height="50"></a>',
      '<a href="https://example.org/a" style="display:inline-block;padding:20px;background:#000;color:#fff">go</a>',
      '<a href="https://example.org/a"><div>go</div></a>',
    ]) {
      await _show(tester, _mail(html));
      await tester.pumpAndSettle();
      final target = html.contains('<img') ? find.byType(Image) : find.text('go', findRichText: true);
      // At the edge of the button, not on its text.
      await tester.tapAt(
        tester.getTopLeft(target) - (html.contains('20px') ? const Offset(12, 12) : const Offset(-3, -8)),
      );
      await tester.pumpAndSettle();
      expect(find.text('https://example.org/a'), findsOneWidget, reason: html);
      await tester.tapAt(const Offset(795, 595));
      await tester.pumpAndSettle();
    }
  });

  testWidgets('what was allowed for one mail does not hold for the next', (tester) async {
    Iterable<RemotePicture> loading() => _images(tester).whereType<RemotePicture>();
    await _show(tester, _mail('<img src="//a.example/1.gif">'));
    await tester.tap(find.byKey(const ValueKey('load-images')));
    await tester.pump();
    expect(loading().map((image) => '${image.uri}'), ['https://a.example/1.gif']);
    await _show(tester, _mail('<img src="https://b.example/2.gif">'));
    expect(loading(), isEmpty);
    expect(find.byKey(const ValueKey('load-images')), findsOneWidget);
  });

  testWidgets('nothing but pictures loads, whatever a style names', (tester) async {
    await _show(
      tester,
      _mail(
        '<link rel=stylesheet href="https://a.example/x.css"><style>@import "https://a.example/y.css";</style>'
        '<table background="https://a.example/1.gif"><tr><td style="background:url(https://a.example/2.gif)">text</table>'
        '<div style="background-image:url(https://a.example/3.gif)">more</div>'
        '<video poster="https://a.example/4.gif"></video><input type=image src="https://a.example/5.gif">',
      ),
    );
    expect(find.byType(Image), findsNothing);
    expect(find.byKey(const ValueKey('load-images')), findsNothing);
    expect(find.text('text', findRichText: true), findsOneWidget);
    for (final box in tester.widgetList<DecoratedBox>(find.byType(DecoratedBox))) {
      expect((box.decoration as BoxDecoration).image, isNull);
    }
  });

  testWidgets('hidden text stays hidden, white space is one space, <br> ends a line', (tester) async {
    await _show(
      tester,
      _mail(
        '<div style="display:none">a</div><p hidden>b</p><div style="max-height:0;overflow:hidden">c</div>'
        '<span style="font-size:0">d</span><div>  one\n  two <b> three</b>  </div><div>four<br></div><div><br></div>'
        '<pre>\n  five\n six</pre>',
      ),
    );
    String text(RichText rich) => rich.text.toPlainText();
    expect(tester.widgetList<RichText>(find.byType(RichText)).map(text), [
      'one two three',
      'four',
      ' ',
      '  five\n six',
    ]);
  });

  testWidgets('a table has the columns it asks for, and cells over several', (tester) async {
    await _show(
      tester,
      _mail(
        '<table width="100%" cellspacing="0" cellpadding="0"><tr><td width="100">a</td><td>b</td><td width="25%">c</td></tr>'
        '<tr><td colspan="2" align="right">d</td><td rowspan="2" valign="bottom">e</td></tr>'
        '<tr><td height="80">f</td><td>g</td></tr></table>',
      ),
    );
    expect(_at(tester, 'a').left, 0);
    expect(_at(tester, 'b').left, 100);
    expect(_at(tester, 'c').left, 300);
    expect(_at(tester, 'd').right, 300);
    expect(_at(tester, 'e').bottom, greaterThan(_at(tester, 'g').bottom));
    expect(tester.getSize(find.byType(HtmlView)).height, greaterThan(120));
  });

  testWidgets('a table made for a page shrinks to a phone; one that cannot is pushed sideways', (tester) async {
    await _show(
      tester,
      _mail(
        '<table width="600"><tr><td><img src="$pixel" width="580" height="290"></td></tr>'
        '<tr><td>${'word ' * 60}</td></tr></table>',
        width: 320,
      ),
    );
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    final picture = tester.getSize(find.byType(Image));
    expect(picture.width, lessThanOrEqualTo(320));
    expect(picture.width / picture.height, closeTo(2, 0.01));

    await _show(tester, _mail('<table><tr>${'<td>${'x' * 30}</td>' * 5}</tr></table><p>after</p>', width: 320));
    expect(tester.takeException(), isNull);
    expect(tester.getSize(find.byType(HtmlView)).width, 320);
    final sideways = tester.state<ScrollableState>(
      find.descendant(of: find.byType(HtmlBody), matching: find.byType(Scrollable)),
    );
    expect(sideways.position.maxScrollExtent, greaterThan(0));
  });

  testWidgets('text can be read on the page of the app and on that of the mail', (tester) async {
    await _show(
      tester,
      _mail(
        '<p style="color:#111">one</p><div style="background:#fff">two</div>'
        '<div style="background:#fff;color:#fff">three</div><p style="color:#e33">four</p>',
        mode: KThemeMode.dark,
      ),
    );
    expect(_colour(tester, 'one'), const Color(0xFFFFFFFF));
    expect(_colour(tester, 'two'), const Color(0xFF000000));
    // Hidden by the mail itself.
    expect(_colour(tester, 'three'), const Color(0xFFFFFFFF));
    expect(_colour(tester, 'four'), const Color(0xFFEE3333));

    await _show(tester, _mail('<p style="color:#111">one</p>'));
    expect(_colour(tester, 'one'), const Color(0xFF111111));
  });

  testWidgets('lists count as they say', (tester) async {
    await _show(
      tester,
      _mail(
        '<ol start=3><li>a<li value=9>b<li>c</ol><ol type=A><li>d</ol><ol type=i reversed><li>e<li>f</ol>'
        '<ol style="list-style-type:lower-alpha" start=27><li>g</ol><ol style="list-style:none"><li>h</ol>',
      ),
    );
    for (final mark in ['3.', '9.', '10.', 'A.', 'ii.', 'i.', 'aa.']) {
      expect(find.text(mark), findsOneWidget, reason: mark);
    }
  });

  testWidgets('details open with a tap', (tester) async {
    await _show(tester, _mail('<details><summary>more</summary><p>all of it</p></details>'));
    expect(find.text('all of it', findRichText: true), findsNothing);
    await tester.tap(find.text('more', findRichText: true));
    await tester.pump();
    expect(find.text('all of it', findRichText: true), findsOneWidget);
  });

  testWidgets('mails as they come are drawn at any width without an error', (tester) async {
    final mails = {
      for (final file in Directory('test/mails').listSync().whereType<File>()) file.path: file.readAsStringSync(),
      'nested': '${'<table><tr><td>' * 30}x',
      'deep': '${'<div style="padding:1px">' * 500}x',
      'quotes': '${'<blockquote>' * 200}x',
      'lists': '${'<ul><li>' * 100}x',
      'spans': '<table><tr><td colspan=999 rowspan=9999>a<td>b<tr><td>c</table>',
      'empty': '<table></table><table><tr></tr></table><ul></ul><p></p><img><hr size=x width=0>',
      'odd sizes':
          '<div style="width:-5px;height:1e9px;padding:-3px;margin:-9px;border:-1px solid;font-size:-2px;line-height:-1">a'
          '</div><td width=0>b</td><img src="$pixel" width=0 height=5><img src="$pixel" height=50%><font size=99>c</font>',
      'loose': '<tr>a<td>b</tr><li>c</li><dd>d</dd><table>e<div>f</div></table>',
    };
    for (final MapEntry(key: name, value: html) in mails.entries) {
      for (final width in [300.0, 360.0, 900.0]) {
        await _show(tester, _mail(html, width: width));
        expect(tester.takeException(), isNull, reason: '$name at $width');
      }
    }
  });
}

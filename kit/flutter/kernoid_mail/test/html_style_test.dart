// SPDX-License-Identifier: MIT
import 'dart:math';

import 'package:flutter/painting.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_mail/compose.dart' show addresses;
import 'package:kernoid_mail/html/reader.dart';
import 'package:kernoid_mail/html/style.dart';
import 'package:kernoid_mail/mail.dart' show textPieces;

const _look = Look(
  text: TextStyle(fontSize: 15, color: Color(0xFF000000), fontFamily: 'x'),
  page: Color(0xFFFFFFFF),
);

Look _lookOf(HtmlElement element, Map<String, String> css) =>
    lookOf(element, css, _look, linkColour: const Color(0xFF000000), mono: 'x');

/// The shortest of a few runs, in microseconds: what the machine does besides only ever adds.
int _time(void Function() work) {
  var best = 1 << 62;
  for (var i = 0; i < 3; i++) {
    final watch = Stopwatch()..start();
    work();
    best = min(best, watch.elapsedMicroseconds);
  }
  return best;
}

/// Eight times the input takes about eight times as long, not sixty-four times. A machine that is busy may get in the
/// way of one measurement, not of all of them.
void _expectLinear(String name, void Function(int size) work) {
  const size = 4000;
  work(size);
  var factor = double.infinity;
  for (var i = 0; i < 6 && factor >= 24; i++) {
    final small = max(_time(() => work(size)), 200);
    factor = min(factor, _time(() => work(size * 8)) / small);
  }
  expect(factor, lessThan(24), reason: name);
}

void main() {
  test('reading a style takes time in proportion to its length', () {
    final styles = <String, String Function(int)>{
      'brackets': (n) => 'a:${'(' * n}',
      'quotes and brackets': (n) => 'a:${'("' * (n ~/ 2)}',
      'both quotes': (n) => 'a:${'"\'' * (n ~/ 2)}\'',
      'spaces': (n) => 'a:x${' ' * n}y',
      'important': (n) => 'a:x${' !important' * (n ~/ 11)}y',
      'declarations': (n) => 'a:b;' * (n ~/ 4),
      'semicolons': (n) => ';' * n,
    };
    for (final MapEntry(key: name, value: style) in styles.entries) {
      _expectLinear(name, (n) => declarations(style(n)));
    }
  });

  test('reading a value takes time in proportion to its length', () {
    final span = HtmlElement('span');
    final values = <String, void Function(String)>{
      'length': (text) => length(text, 15),
      'colour': colour,
      'background': (text) => Box.of({'background': text}, span, _look),
      'border': (text) => Box.of({'border': text}, span, _look),
      'margin': (text) => Box.of({'margin': text}, span, _look),
      'font': (text) => _lookOf(span, {'font': text}),
      'line height': (text) => _lookOf(span, {'line-height': text}),
      'font family': (text) => _lookOf(span, {'font-family': text}),
      'face': (text) => _lookOf(HtmlElement('font', {'face': text}), const {}),
      'width': (text) => attributeLength(HtmlElement('td', {'width': text}), 'width'),
    };
    for (final piece in ['1', '1.', 'a(', ' ', '(', '1 ', '%', 'em ', '#', '1px/', 'rgb(', ',', '"']) {
      for (final MapEntry(key: name, value: read) in values.entries) {
        _expectLinear('$name of $piece', (n) => read('${piece * (n ~/ piece.length)}!'));
      }
    }
  });

  test('a long style on formatting that goes on in every paragraph is read once', () {
    _expectLinear('formatting', (n) {
      final tree = readHtml('<b style="${'a:b;' * (n ~/ 4)}">${'<p>x' * (n ~/ 40)}');
      final open = <HtmlNode>[tree];
      while (open.isNotEmpty) {
        final node = open.removeLast();
        if (node is! HtmlElement) continue;
        stylesOf(node);
        open.addAll(node.children);
      }
    });
  });

  test('reading addresses takes time in proportion to their length', () {
    for (final piece in ['<', '@', '<@', '<@>', ' ', '>']) {
      _expectLinear('addresses of $piece', (n) => addresses(piece * (n ~/ piece.length)));
    }
    expect(addresses('Kim <kim@x.example>, a@b; <c> <d@e>, nobody, > <<f@g>'), ['kim@x.example', 'a@b', 'd@e', '<f@g']);
  });

  test('of a style without end only the beginning counts', () {
    expect(declarations('color:red;${'x:y;' * maxStyle}width:1px'), {'color': 'red', 'x': 'y'});
    // The declaration the limit cuts through does not count at all.
    expect(declarations('color:red;width:${'1' * maxStyle}'), {'color': 'red'});
    final many = declarations([for (var i = 0; i < maxDeclarations * 2; i++) 'a$i:b'].join(';'));
    expect(many, hasLength(maxDeclarations));
    // A picture within a style does not take the colour beside it away.
    final picture = declarations('background:#123456 url(data:image/png;base64,${'A' * 5000});color:red');
    expect(picture['background'], hasLength(maxValue));
    expect(Box.of(picture, HtmlElement('div'), _look).decoration?.color, const Color(0xFF123456));
    expect(picture['color'], 'red');
  });

  test('declarations end where their quotes and brackets do', () {
    expect(declarations('a:url(x;y);b:";";c:\';\';d:(;e:f'), {
      'a': 'url(x;y)',
      'b': '";"',
      'c': "';'",
      'd': '(',
      'e': 'f',
    });
    expect(declarations('a:b ! IMPORTANT ;c:important;d:!important;e:x!importantly'), {
      'a': 'b',
      'c': 'important',
      'e': 'x!importantly',
    });
  });

  test('cutting a text into pieces takes time in proportion to its length', () {
    final texts = <String, String Function(int)>{
      'one word': (n) => 'x' * (n * 25),
      'lines without spaces': (n) => 'x${'y' * 998}\n' * (n ~/ 40),
      'one break at the start': (n) => '\n ${'x' * (n * 25)}',
    };
    for (final MapEntry(key: name, value: text) in texts.entries) {
      _expectLinear(name, (n) => textPieces(text(n)));
    }
  });

  test('fonts in short', () {
    TextStyle font(String text) => _lookOf(HtmlElement('span'), {'font': text}).text;
    final all = font('italic bold 12px/1.5 Arial, sans-serif');
    expect((all.fontSize, all.fontStyle, all.fontWeight), (12, FontStyle.italic, FontWeight.w700));
    expect(all.fontFamily, 'Arial');
    expect(all.fontFamilyFallback, ['x']);
    expect(font('12px / 1.5 Arial').fontFamily, 'Arial');
    expect(font('10pt Georgia').fontSize, closeTo(13.33, 0.01));
    expect(font('12px').fontSize, 15);
    expect(font('caption').fontSize, 15);
    expect(
      Box.of({'border': '1px solid rgb(1, 2, 3)'}, HtmlElement('div'), _look).decoration?.border?.top.color, //
      const Color(0xFF010203),
    );
  });
}

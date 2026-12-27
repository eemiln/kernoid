// SPDX-License-Identifier: MIT
import 'package:flutter/painting.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kernoid_mail/html/reader.dart';
import 'package:kernoid_mail/html/style.dart';
import 'package:kernoid_mail/html/view.dart' show hasRemotePictures;

/// The tree in short: `p[Hello b[you]]`.
String _short(HtmlNode node) => switch (node) {
  HtmlText(:final text) => text,
  HtmlElement(:final name, :final children) =>
    children.isEmpty ? '<$name>' : '$name[${children.map(_short).join('|')}]',
};

String _read(String html) => readHtml(html).children.map(_short).join('|');

int _depth(HtmlNode node) {
  var deepest = 0;
  final open = [(node, 1)];
  while (open.isNotEmpty) {
    final (next, depth) = open.removeLast();
    if (depth > deepest) deepest = depth;
    if (next is HtmlElement) open.addAll(next.children.map((child) => (child, depth + 1)));
  }
  return deepest;
}

void main() {
  test('tags, attributes and character references', () {
    expect(_read('<P>Hello <B>you</B></P>'), 'p[Hello |b[you]]');
    expect(
      _read('a < b &lt; c &amp;copy; &#8364;&#x20AC;&#128; &unknown; &uuml'),
      'a |<| b < c &copy; €€€ &unknown; ü',
    );
    final element = readHtml('''<a HREF=https://example.org/?a=1&copy=2 title='"x"' hidden data-x = "1">''')
        .children
        .single;
    expect((element as HtmlElement).attributes, {
      'href': 'https://example.org/?a=1&copy=2',
      'title': '"x"',
      'hidden': '',
      'data-x': '1',
    });
    // The first of two attributes counts, as in a browser.
    expect((readHtml('<a href="1" href="2">').children.single as HtmlElement).attributes['href'], '1');
  });

  test('what runs, embeds or describes is left out with all it holds', () {
    for (final html in [
      '<script>alert("</p>")</script>',
      '<SCRIPT src=x></SCRIPT >',
      '<style>p{color:red}</style>',
      '<head><title>x</title><meta charset=utf-8></head>',
      '<iframe src="https://example.org"><p>x</p></iframe>',
      '<object data=x><p>x</p></object>',
      '<svg><script>alert(1)</script><text>x</text></svg>',
      '<template><img src=x></template>',
      '<!-- <p>x</p> -->',
      '<!--[if mso]><p>x</p><![endif]-->',
      '<!-->',
      '<!DOCTYPE html>',
      '<?xml version="1.0"?>',
      '<video><p>x</p></video>',
      '<script>alert(1)',
      '<!-- x',
      '<p title="x',
    ]) {
      expect(_read(html), isEmpty, reason: html);
      if (!html.endsWith('>')) continue;
      expect(_read('$html<p>after</p>'), 'p[after]', reason: html);
    }
    expect(_read('<![if !mso]>shown<![endif]>'), 'shown');
  });

  test('ends that are not written', () {
    expect(_read('<p>a<p>b<div>c</div>'), 'p[a]|p[b]|div[c]');
    expect(_read('<ul><li>a<ul><li>b</ul><li>c</ul>d'), 'ul[li[a|ul[li[b]]]|li[c]]|d');
    expect(_read('<dl><dt>a<dd>b<dt>c</dl>'), 'dl[dt[a]|dd[b]|dt[c]]');
    expect(
      _read('<table><tr><td>a<td>b<tr><td>c<table><tr><td>d</table>e</table>f'),
      'table[tr[td[a]|td[b]]|tr[td[c|table[tr[td[d]]]|e]]]|f',
    );
    // An end tag without a start does nothing; one in a cell does not end what is around the table.
    expect(_read('a</b></p>b'), 'a|b');
    expect(_read('<div><table><tr><td></div>x</table>y</div>z'), 'div[table[tr[td[x]]]|y]|z');
  });

  test('formatting goes on where tags are not nested', () {
    expect(_read('<b>a<i>b</b>c</i>d'), 'b[a|i[b]]|i[c]|d');
    expect(_read('<p><b>a<p>b</b>c'), 'p[b[a]]|b[p[b]]|c');
  });

  test('deep, broken and large input is read in linear time and no deeper than drawn', () {
    final inputs = {
      'nested': '<div>' * 100000,
      'formatting': '<p><b><i>' * 50000,
      'ends': '${'<b>' * 1000}${'</i>' * 200000}',
      'comments': '<!-- ' * 200000,
      'raw': '<script></scrip' * 100000,
      'open tags': '<a b="' * 200000,
      'less': '<' * 500000,
      'references': '&' * 500000,
      'attributes': '<p ${'a=1 ' * 200000}>',
      'dropped': '<svg>' * 200000,
      'tables': '<table><tr><td>' * 50000,
    };
    for (final MapEntry(key: name, value: html) in inputs.entries) {
      final watch = Stopwatch()..start();
      final tree = readHtml(html);
      expect(watch.elapsed, lessThan(const Duration(seconds: 5)), reason: name);
      expect(_depth(tree), lessThanOrEqualTo(maxDepth + 2), reason: name);
    }
  });

  test('pictures on the internet are found, however they are written', () {
    for (final source in ['https://x.example/a.gif', 'HTTP://x.example/a', '//x.example/a', ' https://x.example/a ']) {
      expect(hasRemotePictures(readHtml('<div><IMG alt=x src="$source"></div>')), isTrue, reason: source);
    }
    for (final source in ['cid:1', 'data:image/png;base64,AA==', 'file:///a', '/a.gif', '', 'ftp://x.example/a']) {
      expect(hasRemotePictures(readHtml('<img src="$source">')), isFalse, reason: source);
    }
  });

  test('colours', () {
    expect(colour('#FFF'), const Color(0xFFFFFFFF));
    expect(colour('0a0B0c'), const Color(0xFF0A0B0C));
    expect(colour('#11223380'), const Color(0x80112233));
    expect(colour('Red'), const Color(0xFFFF0000));
    expect(colour('rgb(1, 2, 3)'), const Color(0xFF010203));
    expect(colour('rgba(255 0 0 / 50%)')?.a, closeTo(0.5, 0.01));
    expect(colour('hsl(120, 100%, 50%)'), const Color(0xFF00FF00));
    for (final none in ['inherit', '#12', 'rgb(1,2)', 'url(x)', '', 'rgb(a,b,c)']) {
      expect(colour(none), isNull, reason: none);
    }
  });

  test('lengths and declarations', () {
    expect(length('12px', 10), const Length(12));
    expect(length('9pt', 10), const Length(12));
    expect(length('1.5em', 10), const Length(15));
    expect(length('.5em', 10), const Length(5));
    expect(length('50%', 10), const Length(0.5, isPart: true));
    for (final none in ['auto', '', 'calc(1px + 2px)', '1e999px', '999999999px']) {
      expect(length(none, 10), isNull, reason: none);
    }
    expect(declarations('COLOR : red ; background:url("data:a;b") no-repeat;; x; width:1px !important'), {
      'color': 'red',
      'background': 'url("data:a;b") no-repeat',
      'width': '1px',
    });
    expect(declarations("a:'"), {'a': "'"});
  });
}

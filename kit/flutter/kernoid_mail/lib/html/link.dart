// SPDX-License-Identifier: MIT
// Where a link of a mail leads, so that the person can judge it.
import 'dart:convert';
import 'dart:math';

/// What is worth knowing of a web address.
class LinkTarget {
  LinkTarget._(this.uri, this.host, this.hasUser);

  /// Null for an address whose site has no name that can be one: with a sign in it that ends the name for others, is
  /// not seen or turns the text around, nobody can tell where it leads.
  static LinkTarget? of(Uri uri) {
    var host = uri.host;
    // The brackets of an address of IPv6 are gone here; in a name a colon has a percent sign.
    if (!host.contains(':')) {
      try {
        // Dart keeps characters outside of ASCII with percent signs.
        host = Uri.decodeComponent(host);
      } on ArgumentError {
        return null;
      } on FormatException {
        return null;
      }
      if (host.isEmpty) return null;
      final labels = <String>[];
      for (final label in host.split('.')) {
        final written = _isPlain(label) ? label : _encoded(label);
        if (written == null) return null;
        labels.add(written);
      }
      final written = labels.join('.');
      // What opens is what is shown.
      if (written != host) uri = uri.replace(host: written);
      host = written;
    } else if (!_address6.hasMatch(host)) {
      return null;
    }
    return LinkTarget._(uri, host.split('.').map(_readable).join('.'), uri.userInfo.isNotEmpty);
  }

  /// Whether a label is shown as it is: letters, marks and digits of any script, but none that is blank or not drawn at
  /// all, or only another width of one of ASCII. What is allowed only among certain others stands there (RFC 5892, A.1,
  /// A.2, A.3 and A.7): a joiner after a virama, the dot of Catalan between two l, that of Japanese in Japanese.
  static bool _isPlain(String label) =>
      _plain.hasMatch(label) && (!label.contains('\u30FB') || _japanese.hasMatch(label));

  static const _letter = r'(?![\p{Default_Ignorable_Code_Point}\uFF00-\uFFEF])[\p{L}\p{M}\p{N}_-]';
  static final _plain = RegExp(
    '^(?:$_letter'
    r'|(?<=l)\u00B7(?=l)|\u30FB'
    r'|(?<=[\u094D\u09CD\u0A4D\u0ACD\u0B4D\u0BCD\u0C4D\u0CCD\u0D4D\u0DCA])[\u200C\u200D])*$',
    unicode: true,
  );
  static final _japanese = RegExp(r'[\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Han}]', unicode: true);

  /// `label` in Punycode, if it has pictures in it, or a non-joiner between Arabic letters, which may or may not be
  /// seen there; null if it has anything else that no name can have.
  static String? _encoded(String label) {
    if (!_unclear.hasMatch(label)) return null;
    final text = encodePunycode(label.replaceAll('\uFE0F', '').toLowerCase());
    return text.length > 59 ? null : 'xn--$text';
  }

  // Without the signs that stand for letters or digits, like that of a trademark.
  static final _unclear = RegExp(
    '^(?:$_letter'
    r'|(?![\u0000-\u218F\u2460-\u24FF\u3200-\u33FF\u{1F100}-\u{1F1E5}\u{1F200}-\u{1F2FF}])'
    r'[\p{Extended_Pictographic}\p{Emoji_Modifier}\p{Regional_Indicator}]\uFE0F?'
    r'|(?<=(?=\p{L})\p{Script=Arabic})\u200C(?=(?=\p{L})\p{Script=Arabic}))+$',
    unicode: true,
  );
  static final _address6 = RegExp(r'^[0-9a-fA-F:.]+$');

  final Uri uri;

  /// The site the address leads to, as a browser would show it.
  final String host;

  /// There is something before an `@`, which looks like the site but is not.
  final bool hasUser;

  /// The name of the site has characters that may look just like others.
  bool get isInternational => host.codeUnits.any((unit) => unit > 0x7E) || uri.host.toLowerCase().contains('xn--');

  /// The address itself, in short where it is long.
  String get address {
    final all = '$uri';
    return all.length > 1000 ? '${all.substring(0, 1000)}…' : all;
  }
}

String _readable(String label) {
  if (!label.toLowerCase().startsWith('xn--') || label.length > 63) return label;
  final readable = decodePunycode(label.substring(4));
  return readable != null && LinkTarget._isPlain(readable) ? readable : label;
}

/// The label `text` stands for (RFC 3492, 6.2), without its `xn--`; null for what is none, or has characters that are
/// not shown.
String? decodePunycode(String text) {
  final dash = text.lastIndexOf('-');
  final points = dash > 0 ? ascii.encode(text.substring(0, dash)).toList() : <int>[];
  var (code, index, bias) = (128, 0, 72);
  for (var at = dash > 0 ? dash + 1 : 0; at < text.length;) {
    final before = index;
    var weight = 1;
    for (var step = 36; ; step += 36) {
      if (at >= text.length) return null;
      final digit = switch (text.codeUnitAt(at++)) {
        final c when c >= 0x30 && c <= 0x39 => c - 0x30 + 26,
        final c when (c | 0x20) >= 0x61 && (c | 0x20) <= 0x7A => (c | 0x20) - 0x61,
        _ => -1,
      };
      if (digit < 0) return null;
      index += digit * weight;
      final least = (step - bias).clamp(1, 26);
      if (digit < least) break;
      weight *= 36 - least;
      if (index > 0x7FFFFFFF || weight > 0x7FFFFFFF) return null;
    }
    final length = points.length + 1;
    bias = _adapted(index - before, length, first: before == 0);
    code += index ~/ length;
    index %= length;
    // Control characters, those that turn the direction of text, and what is no character.
    if (code < 0xA1 || code > 0x10FFFF || (code >= 0xD800 && code < 0xE000) || (code >= 0x2000 && code < 0x2070)) {
      return null;
    }
    points.insert(index++, code);
  }
  return String.fromCharCodes(points);
}

/// `label` as Punycode writes it (RFC 3492, 6.3), without its `xn--`.
String encodePunycode(String label) {
  final points = label.runes.toList();
  final plain = points.where((point) => point < 128);
  final text = StringBuffer(String.fromCharCodes(plain));
  if (plain.isNotEmpty) text.write('-');
  final begun = plain.length;
  var (code, delta, bias, done) = (128, 0, 72, begun);
  while (done < points.length) {
    final next = points.where((point) => point >= code).reduce(min);
    delta += (next - code) * (done + 1);
    code = next;
    for (final point in points) {
      if (point < code) delta++;
      if (point != code) continue;
      var rest = delta;
      for (var step = 36; ; step += 36) {
        final least = (step - bias).clamp(1, 26);
        if (rest < least) break;
        text.writeCharCode(_digit(least + (rest - least) % (36 - least)));
        rest = (rest - least) ~/ (36 - least);
      }
      text.writeCharCode(_digit(rest));
      bias = _adapted(delta, done + 1, first: done == begun);
      delta = 0;
      done++;
    }
    delta++;
    code++;
  }
  return '$text';
}

int _digit(int value) => value < 26 ? 0x61 + value : 0x30 + value - 26;

/// The bias for the next number (RFC 3492, 6.1).
int _adapted(int delta, int length, {required bool first}) {
  delta = first ? delta ~/ 700 : delta ~/ 2;
  delta += delta ~/ length;
  var steps = 0;
  for (; delta > 455; steps += 36) {
    delta ~/= 35;
  }
  return steps + 36 * delta ~/ (delta + 38);
}

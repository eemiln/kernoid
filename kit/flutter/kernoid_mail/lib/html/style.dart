// SPDX-License-Identifier: MIT
// What a mail says about its look: the attributes of HTML and the declarations of `style`, as far as they are drawn.
// Style sheets (`<style>`) are not read.
import 'dart:math';

import 'package:flutter/widgets.dart';

import 'names.dart';
import 'reader.dart';

/// A length: pixels, or a part of what is there.
@immutable
class Length {
  const Length(this.value, {this.isPart = false});

  final double value;

  /// `value` is a part (0.5: half) of the room there is, not pixels.
  final bool isPart;

  double within(double room) => isPart ? value * room : value;

  @override
  bool operator ==(Object other) => other is Length && other.value == value && other.isPart == isPart;

  @override
  int get hashCode => Object.hash(value, isPart);
}

/// The style of a piece of text, handed down from element to element.
@immutable
class Look {
  const Look({
    required this.text,
    required this.page,
    this.background,
    this.hasOwnColour = false,
    this.align = TextAlign.start,
    this.blockAlign,
    this.preformatted = false,
    this.upperCase = false,
    this.link,
  });

  final TextStyle text;

  /// The colour of the app's page the mail is drawn on.
  final Color page;

  /// The background the mail itself gave, if any.
  final Color? background;

  /// The mail said what colour its text has.
  final bool hasOwnColour;

  final TextAlign align;

  /// Where blocks narrower than the room go (`align`, `<center>`); null where they stand by themselves.
  final Alignment? blockAlign;

  final bool preformatted;
  final bool upperCase;

  /// Where a tap leads.
  final String? link;

  double get size => text.fontSize!;

  Look copyWith({
    TextStyle? text,
    Color? background,
    bool? hasOwnColour,
    TextAlign? align,
    Alignment? blockAlign,
    bool? preformatted,
    bool? upperCase,
    String? link,
  }) => Look(
    text: text ?? this.text,
    page: page,
    background: background ?? this.background,
    hasOwnColour: hasOwnColour ?? this.hasOwnColour,
    align: align ?? this.align,
    blockAlign: blockAlign ?? this.blockAlign,
    preformatted: preformatted ?? this.preformatted,
    upperCase: upperCase ?? this.upperCase,
    link: link ?? this.link,
  );

  /// The text's style as it is drawn. A mail that names its text's colour takes a white page for granted, and one that
  /// names only a background black text: where the app's own look would make either unreadable, the text is black or
  /// white, whichever can be read. What cannot be read by the mail's own doing stays so.
  TextStyle get drawn {
    final on = background ?? page;
    final colour = text.color!;
    if (hasOwnColour == (background != null) || _contrast(colour, on) >= 3) return text;
    if (hasOwnColour && _contrast(colour, const Color(0xFFFFFFFF)) < 1.5) return text;
    return text.copyWith(color: on.computeLuminance() > 0.18 ? const Color(0xFF000000) : const Color(0xFFFFFFFF));
  }
}

double _contrast(Color a, Color b) {
  final (x, y) = (Color.alphaBlend(a, b).computeLuminance(), b.computeLuminance());
  return (max(x, y) + 0.05) / (min(x, y) + 0.05);
}

/// How much of a `style` is read. A mail may hold anything; one that is drawn needs a fraction of these.
const maxStyle = 64 * 1024;
const maxDeclarations = 200;
const maxValue = 512;

/// The declarations of `element`'s `style`. Formatting that goes on in the next paragraph shares its attributes with
/// the element it began as: they are read once for all of them.
Map<String, String> stylesOf(HtmlElement element) =>
    _styles[element.attributes] ??= declarations(element.attributes['style']);

final _styles = Expando<Map<String, String>>();

/// The declarations of a `style`, later ones before earlier ones; names in lower case. Every character is looked at a
/// fixed number of times.
Map<String, String> declarations(String? style) {
  if (style == null) return const {};
  final result = <String, String>{};
  final closing = _Closing(style);
  final length = min(style.length, maxStyle);
  var start = 0;
  var colon = -1;
  for (var at = 0; at < length || (at == length && length == style.length); at++) {
    final c = at < length ? style.codeUnitAt(at) : 0x3B;
    // A `;` inside of quotes or brackets (`url(data:image/png;base64,…)`) ends nothing.
    if (closing.of(c, at) case final end?) {
      at = end;
      continue;
    }
    if (c == 0x3A && colon < 0) colon = at;
    if (c != 0x3B) continue;
    if (colon >= 0) {
      final name = style.substring(start, colon).trim().toLowerCase();
      final value = _withoutImportant(style.substring(colon + 1, at).trim());
      if (value.isNotEmpty) {
        if (result.length == maxDeclarations && !result.containsKey(name)) return result;
        result[name] = value.length > maxValue ? value.substring(0, maxValue) : value;
      }
    }
    start = at + 1;
    colon = -1;
  }
  return result;
}

/// Finds where quotes and brackets end. What is not closed is searched for only once, not from every place it opens.
class _Closing {
  _Closing(this.text);

  final String text;
  final _missing = <String>{};

  /// Where the quote or bracket `c` at `at` is closed; null if it is neither, or never closed.
  int? of(int c, int at) => switch (c) {
    0x22 => _find('"', at),
    0x27 => _find("'", at),
    0x28 => _find(')', at),
    _ => null,
  };

  int? _find(String sign, int at) {
    if (_missing.contains(sign)) return null;
    final end = text.indexOf(sign, at + 1);
    if (end >= 0) return end;
    _missing.add(sign);
    return null;
  }
}

String _withoutImportant(String value) {
  const word = 'important';
  if (value.length <= word.length || value.substring(value.length - word.length).toLowerCase() != word) return value;
  final rest = value.substring(0, value.length - word.length).trimRight();
  return rest.endsWith('!') ? rest.substring(0, rest.length - 1).trimRight() : value;
}

bool _isDigit(int c) => c >= 0x30 && c <= 0x39;
bool _isSmallLetter(int c) => c >= 0x61 && c <= 0x7A;
bool _isWhite(int c) => c == 0x20 || (c >= 0x09 && c <= 0x0D);

/// Behind the number (`12`, `-1.5`, `.5`) that begins at `at`; `at` itself where none does.
int _numberEnd(String text, int at) {
  var end = at;
  if (end < text.length && (text.codeUnitAt(end) == 0x2B || text.codeUnitAt(end) == 0x2D)) end++;
  var digits = 0;
  while (end < text.length && _isDigit(text.codeUnitAt(end))) {
    end++;
    digits++;
  }
  if (end < text.length && text.codeUnitAt(end) == 0x2E) {
    end++;
    while (end < text.length && _isDigit(text.codeUnitAt(end))) {
      end++;
      digits++;
    }
  }
  return digits == 0 ? at : end;
}

/// A length of CSS; `em` is the size of the text, `100%` of what. Null for `auto` and what is none.
Length? length(String? text, double em) {
  if (text == null) return null;
  final all = text.trim().toLowerCase();
  final end = _numberEnd(all, 0);
  // No number that means a length has so many digits.
  if (end == 0 || end > 40) return null;
  final unit = all.substring(end).trimLeft();
  if (unit.isNotEmpty && unit != '%' && !unit.codeUnits.every(_isSmallLetter)) return null;
  final value = double.parse(all.substring(0, end));
  if (!value.isFinite || value.abs() > 100000) return null;
  return switch (unit) {
    '%' => Length(value / 100, isPart: true),
    'em' => Length(value * em),
    'rem' => Length(value * _rem),
    'pt' => Length(value * 4 / 3),
    'pc' => Length(value * 16),
    'in' => Length(value * 96),
    'cm' => Length(value * 96 / 2.54),
    'mm' => Length(value * 96 / 25.4),
    'ex' || 'ch' => Length(value * em / 2),
    'px' => Length(value),
    // Only nothing goes without a unit – but mail writes `width: 600`, too.
    _ => Length(value),
  };
}

const _rem = 15.0;

/// Pixels of a length that is not negative; a part counts as nothing.
double _pixels(String? text, double em) {
  final found = length(text, em);
  return found == null || found.isPart ? 0 : max(0, found.value);
}

/// A colour of CSS or HTML; null for what is none, and for `inherit` and its like.
Color? colour(String? text) {
  if (text == null || text.length > maxValue) return null;
  final value = text.trim().toLowerCase();
  if (value == 'transparent') return const Color(0x00000000);
  if (colours[value] case final rgb?) return Color(0xFF000000 | rgb);
  if (_hex.firstMatch(value) case final match?) {
    var digits = match[1]!;
    if (digits.length < 6) digits = digits.split('').map((d) => '$d$d').join();
    final rgb = int.parse(digits.substring(0, 6), radix: 16);
    final alpha = digits.length == 8 ? int.parse(digits.substring(6), radix: 16) : 0xFF;
    return Color(alpha << 24 | rgb);
  }
  final match = _function.firstMatch(value);
  if (match == null) return null;
  final parts = match[2]!.split(RegExp(r'[\s,/]+')).where((part) => part.isNotEmpty).toList();
  if (parts.length < 3) return null;
  double? number(int index, double whole) {
    final part = parts[index];
    final value = double.tryParse(part.replaceFirst(RegExp(r'(%|deg)$'), ''));
    return value == null || !value.isFinite ? null : (part.endsWith('%') ? value / 100 * whole : value);
  }

  final alpha = parts.length > 3 ? (number(3, 1) ?? 1).clamp(0.0, 1.0) : 1.0;
  if (match[1]!.startsWith('rgb')) {
    final rgb = [for (var i = 0; i < 3; i++) number(i, 255)?.clamp(0, 255).round()];
    if (rgb.contains(null)) return null;
    return Color.fromRGBO(rgb[0]!, rgb[1]!, rgb[2]!, alpha);
  }
  final (h, s, l) = (number(0, 360), number(1, 1), number(2, 1));
  if (h == null || s == null || l == null) return null;
  return HSLColor.fromAHSL(alpha, h % 360, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0)).toColor();
}

final _hex = RegExp(r'^#?([0-9a-f]{8}|[0-9a-f]{6}|[0-9a-f]{3,4})$');
final _function = RegExp(r'^(rgba?|hsla?)\(([^)]*)\)$');

/// The box around an element.
@immutable
class Box {
  const Box({
    this.margin = EdgeInsets.zero,
    this.padding = EdgeInsets.zero,
    this.decoration,
    this.width,
    this.maxWidth,
    this.height,
    this.centred = false,
  });

  final EdgeInsets margin;
  final EdgeInsets padding;

  /// The background and the borders; the borders take room beside [padding].
  final BoxDecoration? decoration;
  final Length? width;
  final Length? maxWidth;

  /// At least so high.
  final double? height;

  /// `margin: 0 auto`.
  final bool centred;

  EdgeInsets get inner => padding + (decoration?.border?.dimensions.resolve(TextDirection.ltr) ?? EdgeInsets.zero);

  /// The box `css` describes, of an element whose own margin is `margin`.
  factory Box.of(Map<String, String> css, HtmlElement element, Look look, {EdgeInsets margin = EdgeInsets.zero}) {
    final em = look.size;
    final (edges, centred) = _margin(css, em, margin);
    final background = _background(css, element);
    final border = _border(css, em, look.text.color!);
    final radius = _pixels(css['border-radius']?.split(RegExp(r'[\s/]+')).first, em);
    final uniform = border == null || border.isUniform;
    return Box(
      margin: edges,
      padding: _edges(css, 'padding', em, EdgeInsets.zero),
      decoration: background == null && border == null
          ? null
          : BoxDecoration(
              color: background,
              border: border,
              // Flutter rounds only borders that are the same all around.
              borderRadius: radius > 0 && uniform ? BorderRadius.circular(radius) : null,
            ),
      width: length(css['width'], em) ?? attributeLength(element, 'width'),
      maxWidth: length(css['max-width'], em),
      height: switch (length(css['height'] ?? css['min-height'], em) ?? attributeLength(element, 'height')) {
        Length(isPart: false, :final value) when value > 0 => value,
        _ => null,
      },
      centred: centred,
    );
  }
}

/// `width="600"`, `width="50%"` – on the elements that have it.
Length? attributeLength(HtmlElement element, String name) {
  if (!const {'table', 'td', 'th', 'img', 'hr', 'col'}.contains(element.name)) return null;
  final match = RegExp(r'^\s*(\d{1,20}(?:\.\d{1,20})?)\s*(%?)').firstMatch(element.attributes[name] ?? '');
  if (match == null) return null;
  final value = double.parse(match[1]!);
  if (value <= 0 || value > 100000) return null;
  return match[2] == '%' ? Length(value / 100, isPart: true) : Length(value);
}

Color? _background(Map<String, String> css, HtmlElement element) {
  final said = css['background-color'] ?? css['background'];
  if (said != null) {
    // `background: #fff url(…) no-repeat`: of it all only the colour is drawn.
    final found = colour(said) ?? _words(said).map(colour).nonNulls.firstOrNull;
    if (found != null) return found.a == 0 ? null : found;
  }
  return colour(element.attributes['bgcolor']);
}

/// The background an element gives itself, for what is within it.
Color? backgroundOf(Map<String, String> css, HtmlElement element) => _background(css, element);

/// Words apart from each other, `rgb(1, 2, 3)` one of them.
Iterable<String> _words(String text) sync* {
  final closing = _Closing(text);
  int? start;
  for (var at = 0; at <= text.length; at++) {
    final c = at < text.length ? text.codeUnitAt(at) : 0x20;
    if (c != 0x28 && !_isWhite(c)) {
      start ??= at;
      continue;
    }
    if (start == null) continue;
    final end = c == 0x28 ? closing.of(c, at) : null;
    yield text.substring(start, end == null ? at : end + 1);
    start = null;
    if (end != null) at = end;
  }
}

(EdgeInsets, bool) _margin(Map<String, String> css, double em, EdgeInsets own) {
  final sides = _sides(css, 'margin');
  final centred = sides[1]?.toLowerCase() == 'auto' && sides[3]?.toLowerCase() == 'auto';
  return (_edges(css, 'margin', em, own), centred);
}

/// Top, right, bottom and left of `margin` or `padding`.
List<String?> _sides(Map<String, String> css, String name) {
  final all = css[name]?.split(RegExp(r'\s+'));
  String? of(int side) => switch (all?.length) {
    null || 0 => null,
    1 => all![0],
    2 => all![side.isEven ? 0 : 1],
    3 => all![side == 3 ? 1 : side],
    _ => all![side],
  };
  const names = ['top', 'right', 'bottom', 'left'];
  return [for (var i = 0; i < 4; i++) css['$name-${names[i]}'] ?? of(i)];
}

EdgeInsets _edges(Map<String, String> css, String name, double em, EdgeInsets own) {
  final sides = _sides(css, name);
  double side(int index, double otherwise) => sides[index] == null ? otherwise : _pixels(sides[index], em);
  return EdgeInsets.fromLTRB(side(3, own.left), side(0, own.top), side(1, own.right), side(2, own.bottom));
}

Border? _border(Map<String, String> css, double em, Color text) {
  BorderSide side(String name) {
    var width = 3.0;
    var line = '';
    var lineColour = text;
    void read(String? value) {
      for (final word in _words(value ?? '')) {
        final lower = word.toLowerCase();
        if (_lines.contains(lower)) {
          line = lower;
        } else if (const {'thin': 1.0, 'medium': 3.0, 'thick': 5.0}[lower] case final known?) {
          width = known;
        } else if (length(lower, em) case final found? when !lower.startsWith('#')) {
          width = found.isPart ? 0 : max(0, found.value);
        } else if (colour(lower) case final found?) {
          lineColour = found;
        }
      }
    }

    read(css['border']);
    read(css['border-width']?.split(RegExp(r'\s+')).first);
    read(css['border-style']?.split(RegExp(r'\s+')).first);
    read(css['border-color']);
    read(css['border-$name']);
    read(css['border-$name-width']);
    read(css['border-$name-style']);
    read(css['border-$name-color']);
    if (line.isEmpty || line == 'none' || line == 'hidden' || width == 0 || lineColour.a == 0) return BorderSide.none;
    return BorderSide(color: lineColour, width: min(width, 100));
  }

  if (!css.keys.any((name) => name.startsWith('border') && !name.endsWith('radius'))) return null;
  final border = Border(top: side('top'), right: side('right'), bottom: side('bottom'), left: side('left'));
  return border.dimensions == EdgeInsets.zero ? null : border;
}

const _lines = {'none', 'hidden', 'solid', 'dashed', 'dotted', 'double', 'groove', 'ridge', 'inset', 'outset'};

const _headings = {'h1': 2.0, 'h2': 1.5, 'h3': 1.17, 'h4': 1.0, 'h5': 0.83, 'h6': 0.67};

/// The look within `element`: what its name says, its attributes, then its `style`.
Look lookOf(
  HtmlElement element,
  Map<String, String> css,
  Look look, {
  required Color linkColour,
  required String mono,
}) {
  var text = look.text;
  final attributes = element.attributes;
  var result = look;
  switch (element.name) {
    case 'b' || 'strong' || 'dt':
      text = text.copyWith(fontWeight: FontWeight.w700);
    case 'th':
      text = text.copyWith(fontWeight: FontWeight.w700);
      result = result.copyWith(align: TextAlign.center);
    case 'h1' || 'h2' || 'h3' || 'h4' || 'h5' || 'h6':
      text = text.copyWith(fontWeight: FontWeight.w700, fontSize: look.size * _headings[element.name]!, height: 1.3);
    case 'i' || 'em' || 'cite' || 'dfn' || 'var' || 'address':
      text = text.copyWith(fontStyle: FontStyle.italic);
    case 'u' || 'ins':
      text = _lined(text, TextDecoration.underline);
    case 's' || 'strike' || 'del':
      text = _lined(text, TextDecoration.lineThrough);
    case 'big':
      text = text.copyWith(fontSize: look.size * 1.2);
    case 'small' || 'sub' || 'sup':
      text = text.copyWith(fontSize: look.size / 1.2);
    case 'code' || 'kbd' || 'samp' || 'tt':
      text = text.copyWith(fontFamily: mono);
    case 'pre':
      text = text.copyWith(fontFamily: mono);
      result = result.copyWith(preformatted: true);
    case 'mark':
      text = text.copyWith(backgroundColor: const Color(0xFFFFFF00), color: const Color(0xFF000000));
      result = result.copyWith(background: const Color(0xFFFFFF00), hasOwnColour: true);
    case 'center':
      result = result.copyWith(align: TextAlign.center, blockAlign: Alignment.topCenter);
    case 'a' when (attributes['href'] ?? '').trim().isNotEmpty:
      text = _lined(text, TextDecoration.underline).copyWith(color: linkColour, decorationColor: linkColour);
      // On a background of the mail's own, the app's accent may be hard to read: [Look.drawn] sees to it.
      result = result.copyWith(link: attributes['href']!.trim(), hasOwnColour: look.background != null ? false : null);
    case 'font':
      final size = int.tryParse(attributes['size']?.trim() ?? '');
      const sizes = [0.63, 0.82, 1.0, 1.13, 1.5, 2.0, 3.0];
      if (size != null) {
        final relative = RegExp(r'^\s*[+-]').hasMatch(attributes['size']!);
        text = text.copyWith(fontSize: _rem * sizes[((relative ? size + 3 : size) - 1).clamp(0, 6)]);
      }
      if (colour(attributes['color']) case final found?) {
        text = text.copyWith(color: found, decorationColor: found);
        result = result.copyWith(hasOwnColour: true);
      }
      text = _family(text, attributes['face'], mono);
    case 'body':
      break;
  }
  if (const {'td', 'th', 'tr', 'tbody', 'thead', 'tfoot', 'div', 'p', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6'} //
      .contains(element.name)) {
    final align = attributes['align']?.trim().toLowerCase();
    if (_aligns[align] case final found?) result = result.copyWith(align: found, blockAlign: _blockAligns[found]);
  }
  if (colour(attributes['text']) case final found?) {
    text = text.copyWith(color: found);
    result = result.copyWith(hasOwnColour: true);
  }
  if (css.isNotEmpty) {
    if (colour(css['color']) case final found?) {
      text = text.copyWith(color: found, decorationColor: found);
      result = result.copyWith(hasOwnColour: true);
    }
    if (css['font'] case final font?) text = _font(text, font, look.size, mono);
    if (_size(css['font-size'], look.size) case final found?) text = text.copyWith(fontSize: found);
    text = _family(text, css['font-family'], mono);
    if (_weight(css['font-weight'], look.text.fontWeight) case final found?) text = text.copyWith(fontWeight: found);
    text = switch (css['font-style']?.toLowerCase()) {
      'italic' || 'oblique' => text.copyWith(fontStyle: FontStyle.italic),
      'normal' => text.copyWith(fontStyle: FontStyle.normal),
      _ => text,
    };
    if ((css['text-decoration'] ?? css['text-decoration-line'])?.toLowerCase() case final said?) {
      if (said.contains('none')) text = text.copyWith(decoration: TextDecoration.none);
      if (said.contains('underline')) text = _lined(text, TextDecoration.underline);
      if (said.contains('line-through')) text = _lined(text, TextDecoration.lineThrough);
      if (said.contains('overline')) text = _lined(text, TextDecoration.overline);
    }
    if (css['line-height'] case final said?) {
      final factor = double.tryParse(said);
      final found = factor == null ? length(said, 1) : null;
      final height =
          factor ?? (found == null ? null : (_isRelative(said) ? found.value : found.value / text.fontSize!));
      // Lines closer than this lie over each other; `line-height: 0` stands around images.
      if (height != null && height.isFinite && height >= 0.8 && height <= 10) text = text.copyWith(height: height);
    }
    if (length(css['letter-spacing'], text.fontSize!) case Length(isPart: false, :final value)) {
      text = text.copyWith(letterSpacing: value.clamp(-5, 50));
    }
    if (_aligns[css['text-align']?.toLowerCase()] case final found?) result = result.copyWith(align: found);
    switch (css['white-space']?.toLowerCase()) {
      case 'pre' || 'pre-wrap' || 'pre-line' || 'break-spaces':
        result = result.copyWith(preformatted: true);
      case 'normal' || 'nowrap':
        result = result.copyWith(preformatted: false);
    }
    switch (css['text-transform']?.toLowerCase()) {
      case 'uppercase':
        result = result.copyWith(upperCase: true);
      case 'none':
        result = result.copyWith(upperCase: false);
    }
  }
  if (_background(css, element) case final found?) {
    result = result.copyWith(
      background: Color.alphaBlend(found, look.background ?? look.page),
      // Whose colour the text has is asked anew: text the mail coloured before stays the mail's.
    );
  }
  return result.copyWith(text: text);
}

const _aligns = {
  'left': TextAlign.left, 'start': TextAlign.start, 'right': TextAlign.right, 'end': TextAlign.end, //
  'center': TextAlign.center, 'justify': TextAlign.justify, '-webkit-center': TextAlign.center,
};

const _blockAligns = {
  TextAlign.left: Alignment.topLeft,
  TextAlign.right: Alignment.topRight,
  TextAlign.center: Alignment.topCenter,
};

/// Where a table with `align` goes.
Alignment? alignOf(HtmlElement element) => _blockAligns[_aligns[element.attributes['align']?.trim().toLowerCase()]];

bool _isRelative(String text) => const ['em', '%', 'ex', 'ch'].any(text.trimRight().toLowerCase().endsWith);

TextStyle _lined(TextStyle style, TextDecoration line) {
  final now = style.decoration;
  return style.copyWith(
    decoration: now == null || now == TextDecoration.none ? line : TextDecoration.combine([now, line]),
  );
}

double? _size(String? text, double parent) {
  if (text == null) return null;
  const named = {
    'xx-small': 0.6, 'x-small': 0.75, 'small': 0.89, 'medium': 1.0, 'large': 1.2, 'x-large': 1.5, 'xx-large': 2.0, //
  };
  final value = text.trim().toLowerCase();
  if (named[value] case final factor?) return _rem * factor;
  if (value == 'larger') return parent * 1.2;
  if (value == 'smaller') return parent / 1.2;
  final found = length(value, parent);
  return found?.within(parent).clamp(0.0, 200.0);
}

FontWeight? _weight(String? text, FontWeight? parent) {
  switch (text?.trim().toLowerCase()) {
    case null:
      return null;
    case 'bold' || 'bolder':
      return FontWeight.w700;
    case 'normal' || 'lighter':
      return FontWeight.w400;
    case final value:
      final number = int.tryParse(value);
      return number == null ? null : FontWeight(number.clamp(100, 900));
  }
}

/// The fonts a mail names, if the system has them – nothing is loaded –, and the app's own after them.
TextStyle _family(TextStyle style, String? text, String mono) {
  if (text == null || text.length > maxValue) return style;
  final names = [
    for (final name in text.split(','))
      if (name.replaceAll(RegExp('["\']'), '').trim() case final name when name.isNotEmpty) name,
  ];
  if (names.isEmpty || const {'inherit', 'initial', 'unset'}.contains(names.first.toLowerCase())) return style;
  final own = style.fontFamilyFallback?.last ?? style.fontFamily!;
  final last = names.last.toLowerCase() == 'monospace' ? mono : own;
  names.removeWhere(const {'monospace', 'sans-serif', 'serif', 'system-ui', '-apple-system'}.contains);
  if (names.isEmpty) return style.copyWith(fontFamily: last, fontFamilyFallback: [last]);
  return style.copyWith(fontFamily: names.first, fontFamilyFallback: [...names.skip(1).take(6), last]);
}

/// `font: italic bold 12px/1.5 Arial, sans-serif`.
TextStyle _font(TextStyle style, String text, double parent, String mono) {
  // The size is the first word that is a number with a unit; the fonts follow it and the height of a line.
  for (var at = 0; at < text.length; at++) {
    if (_isWhite(text.codeUnitAt(at))) continue;
    final start = at;
    final number = _numberEnd(text, start);
    while (at < text.length && !_isWhite(text.codeUnitAt(at)) && text.codeUnitAt(at) != 0x2F) {
      at++;
    }
    if (number == start || number == at) continue;
    final size = _size(text.substring(start, at), parent);
    if (size == null) continue;
    var rest = text.substring(at).trimLeft();
    if (rest.startsWith('/')) {
      rest = rest.substring(1).trimLeft();
      final end = rest.indexOf(RegExp(r'\s'));
      rest = end < 0 ? '' : rest.substring(end);
    }
    if (rest.trim().isEmpty) return style;
    final before = text.substring(0, start).toLowerCase();
    return _family(
      style.copyWith(
        fontStyle: before.contains('italic') ? FontStyle.italic : FontStyle.normal,
        fontWeight: before.contains('bold') ? FontWeight.w700 : FontWeight.w400,
        fontSize: size,
      ),
      rest,
      mono,
    );
  }
  return style;
}

// SPDX-License-Identifier: MIT
// The boxes a mail is laid out in. All of them can say how wide they would like to be – a table asks its cells.
import 'dart:math';

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

import 'style.dart';

/// Gives its child a width of the mail's own – never more than there is – and puts it where `align` says. Without a
/// width the child is as wide as the room, or, with [shrink], as its content.
class SizedBlock extends SingleChildRenderObjectWidget {
  const SizedBlock({
    super.key,
    this.width,
    this.maxWidth,
    this.minHeight = 0,
    this.align = Alignment.topLeft,
    this.shrink = false,
    super.child,
  });

  final Length? width;
  final Length? maxWidth;
  final double minHeight;
  final Alignment align;
  final bool shrink;

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderSizedBlock(this);

  @override
  void updateRenderObject(BuildContext context, covariant RenderObject renderObject) =>
      (renderObject as _RenderSizedBlock).block = this;
}

class _RenderSizedBlock extends RenderShiftedBox {
  _RenderSizedBlock(this._block) : super(null);

  SizedBlock _block;
  set block(SizedBlock block) {
    _block = block;
    markNeedsLayout();
  }

  double? get _pixels => switch (_block.width) {
    Length(isPart: false, :final value) => value,
    _ => null,
  };

  double _capped(double width) => switch (_block.maxWidth) {
    Length(isPart: false, :final value) => min(width, max(0, value)),
    _ => width,
  };

  @override
  double computeMinIntrinsicWidth(double height) => super.computeMinIntrinsicWidth(double.infinity);

  @override
  double computeMaxIntrinsicWidth(double height) =>
      _capped(max(_pixels ?? super.computeMaxIntrinsicWidth(double.infinity), computeMinIntrinsicWidth(height)));

  BoxConstraints _inner(BoxConstraints constraints) {
    final room = constraints.maxWidth;
    final child = this.child!;
    var width = switch (_block.width) {
      final wanted? when !wanted.isPart || room.isFinite => max(0.0, wanted.within(room)),
      _ when _block.shrink || !room.isFinite => child.getMaxIntrinsicWidth(double.infinity),
      _ => room,
    };
    if (_block.maxWidth case final most? when !most.isPart || room.isFinite) {
      width = min(width, max(0, most.within(room)));
    }
    return BoxConstraints(minWidth: min(width, room), maxWidth: min(width, room), minHeight: _block.minHeight);
  }

  @override
  Size computeDryLayout(covariant BoxConstraints constraints) {
    final child = this.child;
    if (child == null) return constraints.smallest;
    return constraints.constrain(child.getDryLayout(_inner(constraints)));
  }

  @override
  double? computeDryBaseline(covariant BoxConstraints constraints, TextBaseline baseline) =>
      child?.getDryBaseline(_inner(constraints), baseline);

  @override
  double computeMinIntrinsicHeight(double width) => computeDryLayout(BoxConstraints(maxWidth: width)).height;

  @override
  double computeMaxIntrinsicHeight(double width) => computeMinIntrinsicHeight(width);

  @override
  void performLayout() {
    final child = this.child;
    if (child == null) {
      size = constraints.smallest;
      return;
    }
    child.layout(_inner(constraints), parentUsesSize: true);
    size = constraints.constrain(child.size);
    final over = size - child.size as Offset;
    (child.parentData! as BoxParentData).offset = Offset(_block.align.alongOffset(over).dx, 0);
  }
}

/// A picture: as large as the mail or the file says, smaller where there is less room. It asks for no room of its own,
/// so that a table shrinks its pictures before it grows wider than the screen.
class PictureBox extends SingleChildRenderObjectWidget {
  const PictureBox({super.key, super.child});

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderPictureBox();
}

class _RenderPictureBox extends RenderProxyBox {
  @override
  double computeMinIntrinsicWidth(double height) => min(24, super.computeMaxIntrinsicWidth(double.infinity));
}

/// A cell of an [HtmlTable].
class TableCellBox extends ParentDataWidget<CellData> {
  const TableCellBox({
    super.key,
    required this.row,
    required this.column,
    required this.columns,
    required this.rows,
    this.width,
    this.height = 0,
    this.vertical = 0.5,
    this.decoration,
    required super.child,
  });

  final int row;
  final int column;
  final int columns;
  final int rows;
  final Length? width;
  final double height;

  /// 0: at the top, 1: at the bottom.
  final double vertical;
  final BoxDecoration? decoration;

  @override
  void applyParentData(RenderObject renderObject) {
    (renderObject.parentData! as CellData).cell = this;
    final table = renderObject.parent;
    if (table is RenderObject) table.markNeedsLayout();
  }

  @override
  Type get debugTypicalAncestorWidgetClass => HtmlTable;
}

class CellData extends ContainerBoxParentData<RenderBox> {
  late TableCellBox cell;
  Rect area = Rect.zero;
}

/// A table of HTML: columns as wide as their content and the mail ask for, cells over several rows and columns.
class HtmlTable extends MultiChildRenderObjectWidget {
  const HtmlTable({
    super.key,
    required this.columns,
    required this.rows,
    this.width,
    this.spacing = 0,
    this.room,
    required List<TableCellBox> super.children,
  });

  final int columns;
  final int rows;
  final Length? width;
  final double spacing;

  /// The width there is, where the table may be wider and be scrolled.
  final double? room;

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderTable(this);

  @override
  void updateRenderObject(BuildContext context, covariant RenderObject renderObject) =>
      (renderObject as _RenderTable).table = this;
}

class _RenderTable extends RenderBox
    with ContainerRenderObjectMixin<RenderBox, CellData>, RenderBoxContainerDefaultsMixin<RenderBox, CellData> {
  _RenderTable(this._table);

  HtmlTable _table;
  set table(HtmlTable table) {
    _table = table;
    markNeedsLayout();
  }

  /// The least and the most each column wants; kept until something changes, as every layout asks.
  (List<double>, List<double>)? _wants;

  @override
  void markNeedsLayout() {
    _wants = null;
    super.markNeedsLayout();
  }

  @override
  void setupParentData(RenderBox child) {
    if (child.parentData is! CellData) child.parentData = CellData();
  }

  Iterable<(RenderBox, TableCellBox)> get _cells sync* {
    for (var child = firstChild; child != null; child = childAfter(child)) {
      yield (child, (child.parentData! as CellData).cell);
    }
  }

  double get _gaps => _table.spacing * (_table.columns + 1);

  (List<double>, List<double>) _columnWants() {
    if (_wants case final wants?) return wants;
    final least = List.filled(_table.columns, 0.0);
    final most = List.filled(_table.columns, 0.0);
    final wide = <(RenderBox, TableCellBox)>[];
    for (final (child, cell) in _cells) {
      if (cell.columns > 1) {
        wide.add((child, cell));
        continue;
      }
      final (low, high) = _cellWants(child, cell);
      least[cell.column] = max(least[cell.column], low);
      most[cell.column] = max(most[cell.column], high);
    }
    for (final (child, cell) in wide) {
      final (low, high) = _cellWants(child, cell);
      final inside = _table.spacing * (cell.columns - 1);
      _widen(least, cell, low - inside, most);
      _widen(most, cell, high - inside, most);
    }
    for (var i = 0; i < least.length; i++) {
      most[i] = max(most[i], least[i]);
    }
    return _wants = (least, most);
  }

  static (double, double) _cellWants(RenderBox child, TableCellBox cell) {
    final low = child.getMinIntrinsicWidth(double.infinity);
    final high = child.getMaxIntrinsicWidth(double.infinity);
    return switch (cell.width) {
      Length(isPart: false, :final value) => (low, max(low, value)),
      _ => (low, high),
    };
  }

  /// Spreads what a cell over several columns needs beyond them, by what they want already.
  static void _widen(List<double> widths, TableCellBox cell, double needed, List<double> weights) {
    final columns = [for (var i = 0; i < cell.columns; i++) cell.column + i];
    final missing = needed - columns.fold(0.0, (sum, i) => sum + widths[i]);
    if (missing <= 0) return;
    final weight = columns.fold(0.0, (sum, i) => sum + weights[i]);
    final parts = [for (final i in columns) weight > 0 ? weights[i] / weight : 1 / columns.length];
    for (final (at, i) in columns.indexed) {
      widths[i] += missing * parts[at];
    }
  }

  /// How wide each column is in a room.
  List<double> _columnWidths(double room) {
    final (least, most) = _columnWants();
    double sum(List<double> widths) => widths.fold(0, (sum, width) => sum + width);
    final wanted = switch (_table.width) {
      final width? when room.isFinite => min(width.within(room), room),
      Length(isPart: false, :final value) => value,
      _ => min(sum(most) + _gaps, room),
    };
    final total = max(wanted - _gaps, sum(least));

    final parts = List.filled(_table.columns, 0.0);
    final fixed = List.filled(_table.columns, false);
    for (final (_, cell) in _cells) {
      if (cell.columns > 1) continue;
      if (cell.width case final width?) {
        fixed[cell.column] = true;
        if (width.isPart) parts[cell.column] = max(parts[cell.column], width.value);
      }
    }
    final widths = [for (var i = 0; i < least.length; i++) parts[i] > 0 ? max(least[i], parts[i] * total) : most[i]];
    final over = sum(widths) - total;
    if (over > 0) {
      // Each gives of what it has beyond its least.
      final spare = sum(widths) - sum(least);
      for (var i = 0; i < widths.length; i++) {
        if (spare > 0) widths[i] -= (widths[i] - least[i]) * min(1, over / spare);
      }
    } else if (over < 0) {
      // Those the mail gave no width take the rest, if there are any.
      final free = [
        for (var i = 0; i < widths.length; i++)
          if (!fixed[i]) i,
      ];
      final takers = free.isEmpty ? [for (var i = 0; i < widths.length; i++) i] : free;
      final weight = takers.fold(0.0, (sum, i) => sum + widths[i]);
      for (final i in takers) {
        widths[i] += -over * (weight > 0 ? widths[i] / weight : 1 / takers.length);
      }
    }
    return widths;
  }

  @override
  double computeMinIntrinsicWidth(double height) => _columnWants().$1.fold(_gaps, (sum, width) => sum + width);

  @override
  double computeMaxIntrinsicWidth(double height) {
    final wanted = switch (_table.width) {
      Length(isPart: false, :final value) => value,
      _ => _columnWants().$2.fold(_gaps, (sum, width) => sum + width),
    };
    return max(wanted, computeMinIntrinsicWidth(height));
  }

  @override
  double computeMinIntrinsicHeight(double width) => computeDryLayout(BoxConstraints(maxWidth: width)).height;

  @override
  double computeMaxIntrinsicHeight(double width) => computeMinIntrinsicHeight(width);

  @override
  Size computeDryLayout(covariant BoxConstraints constraints) =>
      constraints.constrain(_layOut(constraints, ChildLayoutHelper.dryLayoutChild, null));

  /// Tables stand on the line of text with their lower edge.
  @override
  double? computeDryBaseline(covariant BoxConstraints constraints, TextBaseline baseline) => null;

  Size _layOut(BoxConstraints constraints, ChildLayouter layout, void Function(RenderBox, Rect, Size)? place) {
    final gap = _table.spacing;
    final widths = _columnWidths(_table.room ?? constraints.maxWidth);
    final left = [gap];
    for (final width in widths) {
      left.add(left.last + width + gap);
    }
    final heights = List.filled(_table.rows, 0.0);
    final sizes = <RenderBox, Size>{};
    final tall = <(RenderBox, TableCellBox)>[];
    for (final (child, cell) in _cells) {
      final size = layout(
        child,
        BoxConstraints.tightFor(width: left[cell.column + cell.columns] - gap - left[cell.column]),
      );
      sizes[child] = size;
      if (cell.rows > 1) {
        tall.add((child, cell));
      } else {
        heights[cell.row] = max(heights[cell.row], max(size.height, cell.height));
      }
    }
    for (final (child, cell) in tall) {
      var there = gap * (cell.rows - 1);
      for (var i = 0; i < cell.rows; i++) {
        there += heights[cell.row + i];
      }
      heights[cell.row + cell.rows - 1] += max(0, max(sizes[child]!.height, cell.height) - there);
    }
    final top = [gap];
    for (final height in heights) {
      top.add(top.last + height + gap);
    }
    if (place != null) {
      for (final (child, cell) in _cells) {
        final area = Rect.fromLTRB(
          left[cell.column],
          top[cell.row],
          left[cell.column + cell.columns] - gap,
          top[cell.row + cell.rows] - gap,
        );
        place(child, area, sizes[child]!);
      }
    }
    return Size(left.last, _table.rows == 0 ? 0 : top.last);
  }

  @override
  void performLayout() {
    size = constraints.constrain(
      _layOut(constraints, ChildLayoutHelper.layoutChild, (child, area, size) {
        final data = child.parentData! as CellData;
        data.area = area;
        data.offset = area.topLeft + Offset(0, max(0, area.height - size.height) * data.cell.vertical);
      }),
    );
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    for (final (child, cell) in _cells) {
      final decoration = cell.decoration;
      if (decoration == null) continue;
      final area = (child.parentData! as CellData).area;
      // No picture in it that would have to load: nothing to hear of later.
      decoration.createBoxPainter().paint(context.canvas, offset + area.topLeft, ImageConfiguration(size: area.size));
    }
    defaultPaint(context, offset);
  }

  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) =>
      defaultHitTestChildren(result, position: position);
}

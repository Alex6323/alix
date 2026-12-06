// The content-unit renderers shared by the review card and the tutor sheet:
// one widget per `ReviewContentUnitModel` kind, the same on both surfaces so
// a tutor answer reads like the card it explains.
import 'dart:io';

import 'package:flutter/material.dart';

import 'package:alix_mobile/review/masked_image.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/shared/code_block.dart';
import 'package:alix_mobile/shared/inline_models.dart';
import 'package:alix_mobile/shared/inline_runs.dart';
import 'package:alix_mobile/theme.dart';

const monoFontFamily = codeBlockFontFamily;

Widget unitWidget(
  ReviewContentUnitModel unit,
  AlixTokens tokens,
  TextStyle style,
  TextAlign textAlign, {
  AskedHoleSpanBuilder? askedHoleSpanBuilder,
}) {
  return switch (unit) {
    ReviewSentenceModel(:final text, :final runs) => runsOrText(
      runs,
      text,
      style: style,
      textAlign: textAlign,
      askedHoleSpanBuilder: askedHoleSpanBuilder,
      wholeCode: true,
    ),
    ReviewCodeModel(:final lines) => codeBlock(lines, tokens.code),
    ReviewDiagramModel() => diagramWidget(unit, answered: true),
    ReviewChecklistModel(:final items) => checklistWidget(
      items,
      tokens,
      style,
      textAlign == TextAlign.center ? TextAlign.start : textAlign,
      askedHoleSpanBuilder: askedHoleSpanBuilder,
    ),
    ReviewTableModel() => tableWidget(
      unit,
      tokens,
      style,
      askedHoleSpanBuilder: askedHoleSpanBuilder,
    ),
    ReviewQuoteModel(:final units) => quoteWidget(
      units,
      tokens,
      style,
      textAlign,
      askedHoleSpanBuilder: askedHoleSpanBuilder,
    ),
  };
}

const _quoteGap = 12.0;
const _quoteRule = 3.0;

/// A quoted block, its own units stacked behind a rule. `surface` is the
/// alignment of what the quotation sits in, not of its own prose.
Widget quoteWidget(
  List<ReviewContentUnitModel> units,
  AlixTokens tokens,
  TextStyle style,
  TextAlign surface, {
  AskedHoleSpanBuilder? askedHoleSpanBuilder,
}) {
  return Container(
    padding: const EdgeInsets.only(left: _quoteGap),
    decoration: BoxDecoration(
      border: Border(left: BorderSide(color: tokens.dim, width: _quoteRule)),
    ),
    child: CodeLineWidth.narrowed(
      by: _quoteGap + _quoteRule,
      child: Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        for (final unit in units)
          unitWidget(
            unit,
            tokens,
            style,
            unit is ReviewSentenceModel ? TextAlign.start : surface,
            askedHoleSpanBuilder: askedHoleSpanBuilder,
          ),
      ],
      ),
    ),
  );
}

Widget tableWidget(
  ReviewTableModel unit,
  AlixTokens tokens,
  TextStyle style, {
  AskedHoleSpanBuilder? askedHoleSpanBuilder,
}) {
  TextAlign cellAlign(int index) => switch (index < unit.aligns.length
      ? unit.aligns[index]
      : ReviewCellAlign.none) {
    ReviewCellAlign.center => TextAlign.center,
    ReviewCellAlign.right => TextAlign.right,
    ReviewCellAlign.none || ReviewCellAlign.left => TextAlign.left,
  };
  Widget cell(List<InlineRunModel> runs, int index, TextStyle cellStyle) {
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 5),
      child: runsOrText(
        runs,
        '',
        style: cellStyle,
        textAlign: cellAlign(index),
        askedHoleSpanBuilder: askedHoleSpanBuilder,
      ),
    );
  }

  return SingleChildScrollView(
    scrollDirection: Axis.horizontal,
    child: Table(
      defaultColumnWidth: const IntrinsicColumnWidth(),
      border: TableBorder.all(color: tokens.dim.withValues(alpha: 0.4)),
      children: [
        TableRow(
          children: [
            for (final (index, runs) in unit.header.indexed)
              cell(runs, index, style.copyWith(fontWeight: FontWeight.w600)),
          ],
        ),
        for (final row in unit.rows)
          TableRow(
            children: [
              for (final (index, runs) in row.indexed)
                cell(runs, index, style),
            ],
          ),
      ],
    ),
  );
}

Widget checklistWidget(
  List<ReviewChecklistItemModel> items,
  AlixTokens tokens,
  TextStyle style,
  TextAlign textAlign, {
  AskedHoleSpanBuilder? askedHoleSpanBuilder,
}) {
  return Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      for (final item in items)
        Padding(
          padding: const EdgeInsets.symmetric(vertical: 3),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                item.checked ? '☑' : '☐',
                style: style.copyWith(
                  color: item.checked ? tokens.good : tokens.dim,
                ),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: runsOrText(
                  item.runs,
                  item.text,
                  style: style,
                  textAlign: textAlign,
                  askedHoleSpanBuilder: askedHoleSpanBuilder,
                ),
              ),
            ],
          ),
        ),
    ],
  );
}

Widget runsOrText(
  List<InlineRunModel>? runs,
  String text, {
  required TextStyle? style,
  TextAlign textAlign = TextAlign.start,
  bool contextHoles = false,
  AlixTokens? tokens,
  AskedHoleSpanBuilder? askedHoleSpanBuilder,
  int? maxLines,
  bool wholeCode = false,
  double? codeFontSize,
  FontWeight? codeFontWeight,
  List<List<InlineRunModel>>? blankWords,
}) {
  final effectiveStyle = style ?? const TextStyle();
  if (runs == null) {
    return Text(
      text,
      style: effectiveStyle,
      textAlign: textAlign,
      maxLines: maxLines,
      overflow: maxLines == null ? null : TextOverflow.ellipsis,
    );
  }
  return InlineRuns(
    runs: runs,
    style: effectiveStyle,
    textAlign: textAlign,
    contextHoles: contextHoles,
    blankColor: tokens?.boltHi,
    mutedBlankColor: tokens?.dim,
    askedHoleSpanBuilder: askedHoleSpanBuilder,
    maxLines: maxLines,
    wholeCode: wholeCode,
    codeFontSize: codeFontSize,
    codeFontWeight: codeFontWeight,
    blankWords: blankWords,
  );
}

Widget diagramWidget(ReviewDiagramModel unit, {required bool answered}) {
  final alt = answered && unit.revealedAlt != null
      ? unit.revealedAlt!
      : unit.alt;
  if (unit.regions.isEmpty) {
    return Semantics(
      label: alt,
      image: true,
      child: Image.file(
        File(unit.src),
        width: unit.width.toDouble(),
        fit: BoxFit.scaleDown,
        errorBuilder: (_, _, _) =>
            PictureMissing(height: unit.height.toDouble()),
      ),
    );
  }
  // A masked diagram is the shipped occlusion surface over the frozen
  // raster: regions are raster-pixel boxes, exactly what MaskedCardImage
  // places against the decoded source size.
  return Semantics(
    label: alt,
    image: true,
    child: Builder(
      builder: (context) => MaskedCardImage(
        provider: FileImage(File(unit.src)),
        image: ReviewImageModel(
          src: unit.src,
          alt: alt,
          regions: unit.regions,
          crop: null,
        ),
        answered: answered,
        height: unit.height.toDouble(),
        onAskedGone: () => ScaffoldMessenger.of(context).showSnackBar(
          const SnackBar(
            content: Text(
              'this card asks about a region outside its diagram',
            ),
          ),
        ),
      ),
    ),
  );
}

Widget codeBlock(
  List<String> lines,
  Color foreground, {
  AlixTokens? blankTokens,
}) {
  final style = codeBlockStyle(foreground);
  final text = lines.join('\n');
  return codeBlockBox(
    child: blankTokens == null || !hasHoleMarker(text)
        ? _CodeLines(lines: lines, style: style)
        : runsOrText(
            [
              InlineRunModel(
                text: text,
                bold: false,
                italic: false,
                code: false,
              ),
            ],
            text,
            style: style,
            contextHoles: true,
            tokens: blankTokens,
          ),
  );
}

const _wrapArrowSize = 13.0;
const _wrapArrowGap = 4.0;

/// The lines of a code block. Where a line is too long for the block, its
/// first visual line keeps the full width and every further one starts with
/// an arrow in a gutter.
class _CodeLines extends StatelessWidget {
  const _CodeLines({required this.lines, required this.style});

  final List<String> lines;
  final TextStyle style;

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, constraints) {
        final whole = Text(lines.join('\n'), style: style);
        final scaler = MediaQuery.textScalerOf(context);
        final gutter = scaler.scale(_wrapArrowSize) + _wrapArrowGap;
        final width = constraints.maxWidth;
        if (!width.isFinite || width <= 2 * gutter) return whole;

        final measured = DefaultTextStyle.of(context).style.merge(style);
        final painter = TextPainter(
          textDirection: Directionality.of(context),
          textScaler: scaler,
        );
        int lineEnd(String text, int start) {
          final end = painter.getLineBoundary(TextPosition(offset: start)).end;
          return end <= start ? text.length : end;
        }

        void layout(String text, double maxWidth) {
          painter.text = TextSpan(text: text, style: measured);
          painter.layout(maxWidth: maxWidth);
        }

        final dim = Theme.of(context).alix.dim;
        final rows = <Widget>[];
        var wrapped = false;
        for (final line in lines) {
          layout(line, width);
          final first = lineEnd(line, 0);
          if (first >= line.length) {
            rows.add(Text(line, style: style));
            continue;
          }
          wrapped = true;
          rows.add(Text(line.substring(0, first), style: style, softWrap: false));
          final rest = line.substring(first);
          layout(rest, width - gutter);
          for (var start = 0; start < rest.length;) {
            final end = lineEnd(rest, start);
            rows.add(
              Row(
                children: [
                  SizedBox(
                    width: gutter,
                    child: Align(
                      alignment: Alignment.centerLeft,
                      child: Icon(
                        Icons.subdirectory_arrow_right,
                        size: _wrapArrowSize,
                        color: dim,
                        applyTextScaling: true,
                      ),
                    ),
                  ),
                  Expanded(
                    child: Text(
                      rest.substring(start, end),
                      style: style,
                      softWrap: false,
                    ),
                  ),
                ],
              ),
            );
            start = end;
          }
        }
        painter.dispose();
        if (!wrapped) return whole;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: rows,
        );
      },
    );
  }
}

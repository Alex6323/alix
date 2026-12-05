import 'package:flutter/material.dart';

class BlankPill extends StatelessWidget {
  const BlankPill({
    super.key,
    required this.asked,
    required this.fontSize,
    required this.color,
    this.wordWidth,
    this.wordLine,
  });

  static const widthEm = 5.0;
  static const heightEm = 1.2;
  static const strokeWidth = 2.0;
  static const askedFillAlpha = 0.16;

  final bool asked;
  final double fontSize;
  final Color color;

  /// The width of the word this blank hides and an empty line in the word's
  /// styles: with both the blank takes the room [FilledBlank] takes.
  final double? wordWidth;
  final InlineSpan? wordLine;

  @override
  Widget build(BuildContext context) {
    final em = MediaQuery.textScalerOf(context).scale(fontSize);
    final width = wordWidth;
    final line = wordLine;
    if (width != null && line != null) {
      return Semantics(
        container: true,
        label: 'blank',
        child: _WordBox(width: width, em: em, color: color, content: line),
      );
    }
    return Semantics(
      container: true,
      label: asked ? 'blank' : 'hidden blank',
      child: SizedBox(
        width: em * widthEm,
        height: em * heightEm,
        child: asked
            ? DecoratedBox(
                decoration: ShapeDecoration(
                  color: color.withValues(alpha: askedFillAlpha),
                  shape: StadiumBorder(
                    side: BorderSide(color: color, width: strokeWidth),
                  ),
                ),
              )
            : CustomPaint(painter: DashedStadiumPainter(color)),
      ),
    );
  }
}

/// A blank with its word shown, centred on one line inside the outline.
class FilledBlank extends StatelessWidget {
  const FilledBlank({
    super.key,
    required this.fontSize,
    required this.color,
    required this.wordWidth,
    required this.word,
  });

  final double fontSize;
  final Color color;
  final double wordWidth;
  final InlineSpan word;

  @override
  Widget build(BuildContext context) => _WordBox(
    width: wordWidth,
    em: MediaQuery.textScalerOf(context).scale(fontSize),
    color: color,
    content: word,
  );
}

class _WordBox extends StatelessWidget {
  const _WordBox({
    required this.width,
    required this.em,
    required this.color,
    required this.content,
  });

  static const paddingEm = 0.4;

  final double width;
  final double em;
  final Color color;
  final InlineSpan content;

  @override
  Widget build(BuildContext context) {
    return DecoratedBox(
      decoration: ShapeDecoration(
        color: color.withValues(alpha: BlankPill.askedFillAlpha),
        shape: StadiumBorder(
          side: BorderSide(color: color, width: BlankPill.strokeWidth),
        ),
      ),
      child: Padding(
        padding: EdgeInsets.symmetric(horizontal: em * paddingEm),
        child: SizedBox(
          width: width,
          child: Text.rich(
            content,
            textAlign: TextAlign.center,
            softWrap: false,
            maxLines: 1,
          ),
        ),
      ),
    );
  }
}

/// The room a word blank takes beside its word, both sides together.
double wordBlankPadding(double em) => 2 * em * _WordBox.paddingEm;

class DashedStadiumPainter extends CustomPainter {
  DashedStadiumPainter(this.color);

  static const dash = 5.0;
  static const gap = 3.5;

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final rect = (Offset.zero & size).deflate(BlankPill.strokeWidth / 2);
    final outline = Path()
      ..addRRect(
        RRect.fromRectAndRadius(rect, Radius.circular(rect.height / 2)),
      );
    final paint = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = BlankPill.strokeWidth;
    for (final metric in outline.computeMetrics()) {
      for (var start = 0.0; start < metric.length; start += dash + gap) {
        canvas.drawPath(metric.extractPath(start, start + dash), paint);
      }
    }
  }

  @override
  bool shouldRepaint(DashedStadiumPainter oldDelegate) =>
      oldDelegate.color != color;
}

WidgetSpan blankPillSpan({
  required bool asked,
  required double fontSize,
  required Color color,
}) {
  return WidgetSpan(
    alignment: PlaceholderAlignment.middle,
    child: BlankPill(asked: asked, fontSize: fontSize, color: color),
  );
}

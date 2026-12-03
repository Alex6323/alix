import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/shared/inline_models.dart';
import 'package:alix_mobile/shared/inline_runs.dart';

InlineRunModel _run(String text, {bool code = false}) =>
    InlineRunModel(text: text, bold: false, italic: false, code: code);

// The test font draws every glyph as a square of the font size, so at size
// 10 a line of 300 holds 30 characters.
const _style = TextStyle(fontSize: 10, height: 1);
const _line = 300.0;
const _lead = 'twenty characters ab ';
const _tail = ' and the rest';

Widget _host(String code, {required bool measured}) {
  final runs = InlineRuns(
    runs: [_run(_lead), _run(code, code: true), _run(_tail)],
    style: _style,
    wholeCode: true,
  );
  return MaterialApp(
    home: Scaffold(
      body: Align(
        alignment: Alignment.topLeft,
        child: SizedBox(
          width: _line,
          child: measured ? CodeLineWidth(width: _line, child: runs) : runs,
        ),
      ),
    ),
  );
}

Set<double> _codeLineTops(WidgetTester tester, String code) {
  final paragraph = tester.renderObject<RenderParagraph>(
    find.byType(RichText).first,
  );
  final plain = paragraph.text.toPlainText();
  final shown = code.replaceAll(' ', ' ');
  var start = plain.indexOf(shown);
  var length = shown.length;
  if (start < 0) {
    final broken = codeSegments(code).join('​');
    start = plain.indexOf(broken);
    length = broken.length;
  }
  expect(start, isNonNegative, reason: 'the code "$code" is in "$plain"');
  return {
    for (final box in paragraph.getBoxesForSelection(
      TextSelection(baseOffset: start, extentOffset: start + length),
    ))
      box.top,
  };
}

void main() {
  const fits = 'let polarity = 1;';
  const tooLong = 'let total: u64 = items.iter().sum();';
  final block = find.byKey(const ValueKey('inline-code-block'));

  testWidgets('a code span that fits on one line is never broken; it moves '
      'to the next line whole', (tester) async {
    expect(fits.length * 10, lessThanOrEqualTo(_line),
        reason: 'fixture: the span fits a line');
    expect((_lead.length + fits.length) * 10, greaterThan(_line),
        reason: 'fixture: the span does not fit after the lead');

    await tester.pumpWidget(_host(fits, measured: false));
    expect(_codeLineTops(tester, fits), hasLength(2),
        reason: 'control: without a line width the span breaks');

    await tester.pumpWidget(_host(fits, measured: true));
    expect(_codeLineTops(tester, fits), hasLength(1),
        reason: 'the span sits on one line');
    expect(block, findsNothing, reason: 'a fitting span stays inline');
  });

  testWidgets('a code span longer than one line becomes a block between '
      'the text before and after it', (tester) async {
    expect(tooLong.length * 10, greaterThan(_line),
        reason: 'fixture: the span exceeds a line');

    await tester.pumpWidget(_host(tooLong, measured: false));
    expect(block, findsNothing,
        reason: 'control: without a line width the span stays inline');

    await tester.pumpWidget(_host(tooLong, measured: true));
    expect(
      find.descendant(of: block, matching: find.text(tooLong)),
      findsOneWidget,
      reason: 'the block holds the span text',
    );
    final lead = tester.getRect(find.textContaining('twenty', findRichText: true));
    final tail = tester.getRect(find.textContaining('the rest', findRichText: true));
    final box = tester.getRect(block);
    expect(lead.bottom, lessThanOrEqualTo(box.top),
        reason: 'lead $lead sits above the block $box');
    expect(box.bottom, lessThanOrEqualTo(tail.top),
        reason: 'tail $tail sits below the block $box');
    expect(
      find.textContaining('and the rest', findRichText: true),
      findsOneWidget,
    );
    final tailText = tester
        .renderObject<RenderParagraph>(
          find.textContaining('the rest', findRichText: true),
        )
        .text
        .toPlainText();
    expect(tailText, 'and the rest',
        reason: 'the space that joined the span to the tail is dropped');
  });
}

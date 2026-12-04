import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/shared/inline_models.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/unit_widgets.dart';
import 'package:alix_mobile/shared/inline_runs.dart';
import 'package:alix_mobile/theme.dart';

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

Widget _quoteHost(String code) {
  final theme = alixDark();
  return MaterialApp(
    theme: theme,
    home: Scaffold(
      body: Align(
        alignment: Alignment.topLeft,
        child: SizedBox(
          width: _line,
          child: CodeLineWidth(
            width: _line,
            child: quoteWidget(
              [
                ReviewSentenceModel(text: code, runs: [_run(code, code: true)]),
              ],
              theme.extension<AlixTokens>()!,
              _style,
              TextAlign.start,
            ),
          ),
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
  final block = find.byType(InlineCodeBlock);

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

  testWidgets('a quotation uses its narrower line when deciding whether '
      'code needs a block', (tester) async {
    const code = '123456789 123456789 123456789';
    expect(
      code.length * 10,
      lessThanOrEqualTo(_line),
      reason: 'fixture: the span fits the inherited line',
    );
    expect(
      code.length * 10,
      greaterThan(_line - 15),
      reason: 'fixture: the span does not fit after the quote inset',
    );

    await tester.pumpWidget(_quoteHost(code));

    expect(
      find.descendant(of: block, matching: find.text(code)),
      findsOneWidget,
      reason: 'a span wider than the nested line must become a block',
    );
  });

  testWidgets('two long inline code spans become two sibling blocks', (
    tester,
  ) async {
    final runs = InlineRuns(
      runs: [
        _run(tooLong, code: true),
        _run(' and '),
        _run('$tooLong again', code: true),
      ],
      style: _style,
      wholeCode: true,
    );
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: CodeLineWidth(
            width: _line,
            child: SizedBox(width: _line, child: runs),
          ),
        ),
      ),
    );

    expect(tester.takeException(), isNull);
    expect(block, findsNWidgets(2));
  });
}

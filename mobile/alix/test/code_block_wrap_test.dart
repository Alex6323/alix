import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/unit_widgets.dart';
import 'package:alix_mobile/shared/blank_pill.dart';
import 'package:alix_mobile/theme.dart';

// The test font draws every glyph 13.25 wide at the block's font size and the
// theme's letter spacing, so the 286 wide inside of a 310 wide block holds 21
// glyphs on a line.
const _blockWidth = 310.0;
const _padding = 12.0;

const _tenA = 'aaaaaaaaaa';
const _tenB = 'bbbbbbbbbb';
const _tenC = 'cccccccccc';
const _tenD = 'dddddddddd';

final _block = find.byKey(const ValueKey('block'));
final _arrows = find.descendant(
  of: _block,
  matching: find.byIcon(Icons.subdirectory_arrow_right),
);

Future<void> _pump(
  WidgetTester tester,
  List<String> lines, {
  double scale = 1,
  bool blanks = false,
}) async {
  await tester.pumpWidget(
    MaterialApp(
      theme: alixDark(),
      home: MediaQuery(
        data: MediaQueryData(textScaler: TextScaler.linear(scale)),
        child: Scaffold(
          body: Align(
            alignment: Alignment.topLeft,
            child: SizedBox(
              key: const ValueKey('block'),
              width: _blockWidth,
              child: codeBlock(
                lines,
                Colors.white,
                blankTokens: blanks ? alixDark().alix : null,
              ),
            ),
          ),
        ),
      ),
    ),
  );
}

/// Every piece of code in the block, top to bottom: its text and whether it
/// starts behind the gutter.
List<(String, bool)> _pieces(WidgetTester tester) {
  final inner = tester.getRect(_block).left + _padding;
  return [
    for (final element in find
        .descendant(of: _block, matching: find.byType(Text))
        .evaluate())
      (
        (element.widget as Text).data!,
        tester.getRect(find.byWidget(element.widget)).left > inner + 0.5,
      ),
  ];
}

void main() {
  testWidgets('a block in which no line wraps is one text with no gutter, at the size it had before wrapped lines were marked', (
    tester,
  ) async {
    final lines = ['fn main() {', '    let x = 1;', '', '}', '$_tenA $_tenB'];
    await _pump(tester, lines);

    expect(_arrows, findsNothing, reason: 'no line wraps, so no arrow');
    expect(
      _pieces(tester),
      [(lines.join('\n'), false)],
      reason: 'the block is one text that starts at the inner edge',
    );
    expect(
      tester.getSize(_block),
      const Size(_blockWidth, 115),
      reason: 'the size measured before the change',
    );
  });

  testWidgets(
    'law: every wrapped continuation line starts with a dim arrow behind a gutter; first lines keep the full width and their leading spaces',
    (tester) async {
      for (final (name, lines, scale, pieces) in [
        (
          'the first line takes two words, each continuation one',
          ['$_tenA $_tenB $_tenC $_tenD'],
          1.0,
          [('$_tenA $_tenB ', false), ('$_tenC ', true), (_tenD, true)],
        ),
        (
          'short lines around a wrapped one stay unmarked',
          ['  short', '$_tenA $_tenB $_tenC', '', '    end'],
          1.0,
          [
            ('  short', false),
            ('$_tenA $_tenB ', false),
            (_tenC, true),
            ('', false),
            ('    end', false),
          ],
        ),
        (
          'a wrapped line keeps its leading spaces',
          ['    $_tenA $_tenB $_tenC'],
          1.0,
          [('    $_tenA ', false), ('$_tenB ', true), (_tenC, true)],
        ),
        (
          'a word longer than a line is cut where the line ends',
          ['$_tenA$_tenB$_tenC$_tenD'],
          1.0,
          [
            ('$_tenA${_tenB}c', false),
            ('ccccccccc$_tenD', true),
          ],
        ),
        (
          'a line that fits at scale 1 wraps at text scale 1.5',
          ['$_tenA $_tenB'],
          1.5,
          [('$_tenA ', false), (_tenB, true)],
        ),
      ]) {
        await _pump(tester, lines, scale: scale);

        final found = _pieces(tester);
        expect(found, pieces, reason: '$name: the visual lines and which are indented');
        expect(
          [for (final (text, _) in found) text].join(),
          lines.join(),
          reason: '$name: the full source text is present',
        );
        final continuations = pieces.where((piece) => piece.$2).length;
        expect(
          _arrows,
          findsNWidgets(continuations),
          reason: '$name: one arrow per continuation line',
        );
        final inner = tester.getRect(_block).left + _padding;
        final indented = [
          for (final element in find
              .descendant(of: _block, matching: find.byType(Text))
              .evaluate())
            if (tester.getRect(find.byWidget(element.widget)).left > inner + 0.5)
              tester.getRect(find.byWidget(element.widget)),
        ];
        for (final (index, element) in _arrows.evaluate().indexed) {
          final icon = element.widget as Icon;
          final arrow = tester.getRect(find.byWidget(icon));
          final line = indented[index];
          expect(
            icon.color,
            alixDark().alix.dim,
            reason: '$name: arrow $index is dim',
          );
          expect(icon.size, 13, reason: '$name: arrow $index is small');
          expect(
            arrow.left,
            greaterThanOrEqualTo(inner),
            reason: '$name: arrow $index starts at the inner edge: $arrow',
          );
          expect(
            arrow.right,
            lessThanOrEqualTo(line.left),
            reason: '$name: arrow $index is left of its line: $arrow, $line',
          );
          expect(
            arrow.center.dy,
            inInclusiveRange(line.top, line.bottom),
            reason: '$name: arrow $index is on its line: $arrow, $line',
          );
          expect(
            line.left - inner,
            lessThanOrEqualTo(24 * scale),
            reason: '$name: the gutter of line $index is narrow: $line',
          );
        }
        expect(tester.takeException(), isNull, reason: '$name: no layout error');
      }
    },
  );

  testWidgets('law: a block that may hold blanks marks its wrapped lines unless it holds one', (
    tester,
  ) async {
    for (final (name, line, pills, arrows) in [
      ('no blank', '$_tenA $_tenB $_tenC', 0, 1),
      ('an asked blank', '$_tenA ⍰ $_tenB $_tenC', 1, 0),
      ('a hidden blank', '$_tenA ⬚ $_tenB $_tenC', 1, 0),
    ]) {
      await _pump(tester, [line], blanks: true);
      expect(
        find.descendant(of: _block, matching: find.byType(BlankPill)),
        findsNWidgets(pills),
        reason: '$name: the blanks drawn as pills',
      );
      expect(_arrows, findsNWidgets(arrows), reason: '$name: the arrows');
      expect(tester.takeException(), isNull, reason: '$name: no layout error');
    }
  });
}

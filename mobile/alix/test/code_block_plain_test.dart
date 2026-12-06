import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_card.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/unit_widgets.dart';
import 'package:alix_mobile/shared/code_block.dart';
import 'package:alix_mobile/shared/inline_runs.dart';
import 'package:alix_mobile/theme.dart';

import 'support/app_fonts.dart';
import 'support/review_card_host.dart';

const _code = ['fn main() {', '    let total = 1;', '}'];
const _before = 'The entry point of a program:';
const _after = 'It returns nothing here.';

final _tokens = alixDark().alix;

List<ReviewContentUnitModel> _units() => [
  sentence([run(_before)]),
  ReviewCodeModel(_code),
  sentence([run(_after)]),
];

Widget _surface(Widget child) => MaterialApp(
  theme: alixDark(),
  home: Scaffold(
    body: Padding(
      padding: const EdgeInsets.all(20),
      child: CodeLineWidth(width: 320, child: child),
    ),
  ),
);

ReviewCardModel _card() => ReviewCardModel(
  front: 'q',
  frontRuns: [run('q')],
  frontUnits: _units(),
  back: const ['a'],
  backRuns: [
    [run('a')],
  ],
  backUnits: _units(),
  answerSteps: const [ReviewAnswerLineModel(backFrom: 0, backTo: 1)],
  reshaped: false,
  note: const [],
  images: const [],
  imagesBack: const [],
);

void main() {
  test('a code block is set at 15 px', () {
    expect(codeBlockStyle(_tokens.code).fontSize, 15);
  });

  setUpAll(loadAppFonts);

  testWidgets('law: a code block has no box, starts at the left edge of the '
      'prose around it and takes the code colour, wherever it is shown', (
    tester,
  ) async {
    usePhoneScreen(tester);
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    final body = TextStyle(color: _tokens.text, fontSize: 15, height: 1.4);

    for (final (name, widget, blocks) in [
      (
        'question and answer of a revealed card',
        reviewCardHost(reviewState(_card()), attempt: attempt, revealed: true),
        2,
      ),
      (
        'a note',
        _surface(
          reviewNoteBody(
            ReviewNoteModel(badge: ReviewBadge.note, units: _units()),
            _tokens,
          ),
        ),
        1,
      ),
      (
        'a tutor answer',
        _surface(
          Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              for (final unit in _units())
                unitWidget(unit, _tokens, body, TextAlign.start),
            ],
          ),
        ),
        1,
      ),
      (
        'a code span too long for its line',
        _surface(
          CodeLineWidth(
            width: 200,
            child: InlineRuns(
              runs: [
                run(_before),
                run(_code.join(' '), code: true),
                run(_after),
              ],
              style: body,
              wholeCode: true,
            ),
          ),
        ),
        1,
      ),
    ]) {
      await tester.pumpWidget(widget);
      await tester.pumpAndSettle();

      final code = find.byWidgetPredicate(
        (widget) =>
            widget is Text &&
            widget.style?.fontFamily == codeBlockFontFamily &&
            (widget.data ?? '').contains('fn main()'),
      );
      expect(code, findsNWidgets(blocks), reason: '$name: its code blocks');
      final proseLefts = [
        for (final element in find
            .textContaining(_before, findRichText: true)
            .evaluate())
          tester.getRect(find.byWidget(element.widget)).left,
      ];
      for (final (index, element) in code.evaluate().indexed) {
        final text = element.widget as Text;
        expect(
          text.style?.color,
          _tokens.code,
          reason: '$name, block $index: the code colour',
        );
        expect(
          tester.getRect(find.byWidget(text)).left,
          proseLefts[index],
          reason: '$name, block $index: code and prose share the left edge',
        );
        expect(
          find.ancestor(
            of: find.byWidget(text),
            matching: find.byWidgetPredicate(
              (widget) =>
                  widget is Container &&
                  widget.decoration is BoxDecoration &&
                  (widget.decoration! as BoxDecoration).borderRadius ==
                      BorderRadius.circular(8),
            ),
          ),
          findsNothing,
          reason: '$name, block $index: no box around the code',
        );
      }
    }

    await tester.pumpWidget(
      reviewCardHost(reviewState(_card()), attempt: attempt, revealed: true),
    );
    await tester.pumpAndSettle();
    await renderShot(tester, '2-code-block');
  });
}

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/shared/code_block.dart';
import 'package:alix_mobile/shared/inline_models.dart';

import 'package:alix_mobile/review/review_models.dart';

import 'support/app_fonts.dart';
import 'support/review_card_host.dart';

const _question = 'What ends the life of a value?';
const _answer = 'Its owner going out of scope.';

ReviewCardModel _card({
  List<InlineRunModel>? front,
  bool frontUnits = false,
  List<InlineRunModel>? back,
}) => ReviewCardModel(
  front: _question,
  frontRuns: front ?? [run(_question)],
  frontUnits: frontUnits ? [sentence(front!)] : null,
  back: const [_answer],
  backRuns: [
    back ?? [run(_answer)],
  ],
  backUnits: [
    sentence(back ?? [run(_answer)]),
  ],
  answerSteps: const [ReviewAnswerLineModel(backFrom: 0, backTo: 1)],
  reshaped: false,
  note: const [],
  images: const [],
  imagesBack: const [],
);

double _questionOpacity(WidgetTester tester) => tester
    .widget<Opacity>(
      find.ancestor(
        of: find.textContaining(_question, findRichText: true),
        matching: find.descendant(
          of: find.byKey(const ValueKey('question-region')),
          matching: find.byType(Opacity),
        ),
      ),
    )
    .opacity;

void main() {
  setUpAll(loadAppFonts);

  testWidgets('a revealed card keeps 20 px under the question and 16 px over '
      'the answer at the hairline', (tester) async {
    usePhoneScreen(tester);
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);

    await tester.pumpWidget(
      reviewCardHost(reviewState(_card()), attempt: attempt, revealed: true),
    );
    await tester.pumpAndSettle();

    final question = tester.getRect(
      find.textContaining(_question, findRichText: true),
    );
    final answer = tester.getRect(
      find.textContaining(_answer, findRichText: true),
    );
    final hairline = tester.getRect(find.byKey(const ValueKey('card-divider')));
    expect(
      (hairline.top - question.bottom, answer.top - hairline.bottom),
      (20.0, 16.0),
      reason: 'question $question, hairline $hairline, answer $answer',
    );
    await renderShot(tester, '3-question-recedes-revealed');
  });

  testWidgets('law: the question is drawn at full strength until the card is '
      'answered and at 62% after', (tester) async {
    usePhoneScreen(tester);
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    const options = ['scope end', 'a move'];

    for (final (name, widget, opacity) in [
      (
        'a card waiting for Reveal',
        reviewCardHost(reviewState(_card()), attempt: attempt),
        1.0,
      ),
      (
        'a revealed card',
        reviewCardHost(reviewState(_card()), attempt: attempt, revealed: true),
        0.62,
      ),
      (
        'a choice card before the pick',
        reviewCardHost(
          reviewState(_card(), mode: ReviewMode.choice, choices: options),
          attempt: attempt,
        ),
        1.0,
      ),
      (
        'an answered choice card',
        reviewCardHost(
          reviewState(_card(), mode: ReviewMode.choice, choices: options),
          attempt: attempt,
          choice: const ReviewChoiceFeedbackModel(
            chosen: 1,
            correct: 0,
            passed: false,
          ),
        ),
        0.62,
      ),
    ]) {
      await tester.pumpWidget(widget);
      await tester.pumpAndSettle();
      expect(_questionOpacity(tester), opacity, reason: name);
      if (name == 'a card waiting for Reveal') {
        await renderShot(tester, '3-question-recedes-waiting');
      }
    }
  });

  testWidgets('law: inline code in the question prose is 17 px regular in the '
      'same line of text; the prose keeps 23 px w600 and answer code its size', (
    tester,
  ) async {
    usePhoneScreen(tester);
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    final front = [run('What does '), run('drop', code: true), run(' end?')];
    final back = [run('The life of '), run('value', code: true), run('.')];

    List<(String?, String?, double?, FontWeight?)> spans(String text) {
      final paragraph = tester.widget<RichText>(
        find.textContaining(text, findRichText: true),
      );
      final found = <(String?, String?, double?, FontWeight?)>[];
      final root = paragraph.text.style;
      paragraph.text.visitChildren((span) {
        if (span is TextSpan && span.text != null) {
          final style = root?.merge(span.style) ?? span.style;
          found.add((
            span.text,
            style?.fontFamily,
            style?.fontSize,
            style?.fontWeight,
          ));
        }
        return true;
      });
      return found;
    }

    for (final (name, units) in [('runs', false), ('units', true)]) {
      await tester.pumpWidget(
        reviewCardHost(
          reviewState(_card(front: front, frontUnits: units, back: back)),
          attempt: attempt,
          revealed: true,
        ),
      );
      await tester.pumpAndSettle();
      expect(
        spans('What does '),
        [
          ('What does ', 'IBM Plex Sans', 23.0, FontWeight.w600),
          ('drop', codeBlockFontFamily, 17.0, FontWeight.w400),
          (' end?', 'IBM Plex Sans', 23.0, FontWeight.w600),
        ],
        reason: 'a question given as $name',
      );
      expect(
        spans('The life of ')[1],
        ('value', codeBlockFontFamily, 18.0, FontWeight.w500),
        reason: 'a question given as $name: the answer code',
      );
    }
    await renderShot(tester, '3-question-inline-code');
  });
}

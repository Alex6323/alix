import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_models.dart';

import 'support/app_fonts.dart';
import 'support/review_card_host.dart';

const _question = 'What ends the life of a value?';
const _answer = 'Its owner going out of scope.';

ReviewCardModel _card() => ReviewCardModel(
  front: _question,
  frontRuns: [run(_question)],
  back: const [_answer],
  backRuns: [
    [run(_answer)],
  ],
  backUnits: [
    sentence([run(_answer)]),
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
}

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_card.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/sketch.dart';
import 'package:alix_mobile/shared/inline_models.dart';
import 'package:alix_mobile/theme.dart';

import 'support/app_fonts.dart';

String _words(String word, int count) => List.filled(count, word).join(' ');

Widget _card({
  required int questionWords,
  int? optionWords,
  int answerLines = 0,
  ReviewChoiceFeedbackModel? choice,
  ReviewMultiChoiceFeedbackModel? multiChoice,
  bool multiple = false,
  required TextEditingController attempt,
}) {
  final question = _words('question', questionWords);
  final answer = [
    for (var line = 1; line <= answerLines; line++)
      'Answer line $line keeps the explanation long enough to overflow.',
  ];
  final card = ReviewCardModel(
    front: question,
    frontRuns: [
      InlineRunModel(text: question, bold: false, italic: false, code: false),
    ],
    back: answer,
    backRuns: [for (final _ in answer) const []],
    backUnits: [
      for (final text in answer)
        ReviewSentenceModel(
          text: text,
          runs: [
            InlineRunModel(text: text, bold: false, italic: false, code: false),
          ],
        ),
    ],
    answerSteps: [ReviewAnswerLineModel(backFrom: 0, backTo: answer.length)],
    reshaped: false,
    note: const [],
    images: const [],
    imagesBack: const [],
  );
  final state = ReviewStateModel(
    card: card,
    mode: optionWords == null ? ReviewMode.flip : ReviewMode.choice,
    depth: optionWords == null ? ReviewDepth.recall : ReviewDepth.recognize,
    introducing: false,
    choices: optionWords == null
        ? null
        : [
            for (var option = 1; option <= (optionWords > 1 ? 4 : 2); option++)
              '$option ${_words('option', optionWords)}',
          ],
    choicesMultiple: optionWords == null ? null : multiple,
    finished: false,
    remaining: 1,
    reviews: 0,
    passed: 0,
    failed: 0,
    introduced: 0,
    partial: 0,
    canRestart: false,
    dueLeft: 1,
    newLeft: 0,
  );
  return MaterialApp(
    theme: alixDark(),
    home: Scaffold(
      body: ReviewCardView(
        state: state,
        revealed: answerLines > 0,
        revealedLines: 0,
        choice: choice,
        multiChoice: multiChoice,
        multiSelected: const {},
        checkFeedback: null,
        typelineChecked: const [],
        tickedKeypoints: const {},
        sketch: Sketch(),
        onSketchBegin: (_, _) {},
        onSketchExtend: (_) {},
        onSketchEnd: () {},
        onSketchTool: (_) {},
        onSketchUndo: () {},
        onSketchClear: () {},
        attemptOpen: false,
        attemptController: attempt,
        typedControllers: const [],
        serverLive: false,
        tutorCard: null,
        verdictGrade: ReviewGrade.pass,
        onChoose: (_) {},
        onToggleChoice: (_) {},
        onSubmitChoices: () {},
        onCheck: (_) {},
        onOpenAttempt: () {},
        onToggleKeypoint: (_) {},
        onReveal: () {},
        onRevealNextLine: () {},
        onIntroduce: () {},
        onGrade: (_) {},
        onOpenTutor: (_) {},
        onOpenTopic: (_) {},
      ),
    ),
  );
}

double _height(WidgetTester tester, String key) =>
    tester.getRect(find.byKey(ValueKey(key))).height;

double _least(double a, double b) => a < b ? a : b;

enum _Split { questionFirst, answerFirst }

enum _Regime { questionWhole, optionsAtFloor, optionsWhole, questionAtFloor }

const _picked = ReviewChoiceFeedbackModel(chosen: 0, correct: 2, passed: false);
final _submitted = ReviewMultiChoiceFeedbackModel(
  chosen: const [0],
  correct: const [0, 2],
  passed: false,
);

void main() {
  setUpAll(loadAppFonts);

  testWidgets(
    'law: until a choice card is answered its question takes the room it '
    'needs and the options keep 38% of the body; every other card and state '
    'gives the answer its room and the question 38%',
    (tester) async {
      addTearDown(tester.view.reset);
      tester.view.physicalSize = const Size(1080, 2280);
      tester.view.devicePixelRatio = 3.0;
      final attempt = TextEditingController();
      addTearDown(attempt.dispose);

      const long = 120;
      const short = 3;
      for (final (
            name,
            fresh,
            questionWords,
            optionWords,
            answerLines,
            choice,
            multiple,
            multiChoice,
            split,
            regime,
            pinned,
          )
          in [
            ('(e) a flip card, long question, long revealed answer', true, long, null, 40, null, false, null, _Split.answerFirst, _Regime.questionAtFloor, (240.16, 390.84)),
            ('(a) long question, long options, unanswered', true, long, 40, 0, null, false, null, _Split.questionFirst, _Regime.optionsAtFloor, null),
            ('(d) row (a) after a pick', false, long, 40, 0, _picked, false, null, _Split.answerFirst, _Regime.questionAtFloor, null),
            ('(b) short question, long options, unanswered', true, short, 40, 0, null, false, null, _Split.questionFirst, _Regime.questionWhole, null),
            ('(c) long question, short options, unanswered', true, long, 1, 0, null, false, null, _Split.questionFirst, _Regime.optionsWhole, null),
            ('(a) as select-all, nothing submitted', true, long, 40, 0, null, true, null, _Split.questionFirst, _Regime.optionsAtFloor, null),
            ('(d) as select-all, submitted', false, long, 40, 0, null, true, _submitted, _Split.answerFirst, _Regime.questionAtFloor, null),
          ]) {
        if (fresh) {
          await tester.pumpWidget(const SizedBox.shrink());
        }
        await tester.pumpWidget(
          _card(
            questionWords: questionWords,
            optionWords: optionWords,
            answerLines: answerLines,
            choice: choice,
            multiple: multiple,
            multiChoice: multiChoice,
            attempt: attempt,
          ),
        );
        await tester.pumpAndSettle();

        final body = _height(tester, 'card-body');
        final available = body - _height(tester, 'card-divider');
        final cap = body * 0.38;
        final questionNeed = _least(
          _height(tester, 'question-content'),
          available,
        );
        final answerNeed = _least(_height(tester, 'answer-content'), available);
        final question = _height(tester, 'question-region');
        final answer = _height(tester, 'answer-region');
        final measured =
            'question region $question needing $questionNeed, answer region '
            '$answer needing $answerNeed, available $available, cap $cap';

        final double expected;
        switch (split) {
          case _Split.questionFirst:
            expected = _least(
              questionNeed,
              available - _least(answerNeed, cap),
            );
          case _Split.answerFirst:
            final floor = _least(questionNeed, cap);
            final left = available - answerNeed;
            expected = _least(questionNeed, left > floor ? left : floor);
        }
        expect(
          (question - expected).abs(),
          lessThanOrEqualTo(1),
          reason: '$name: the question region is $expected high: $measured',
        );
        expect(
          (question + answer - available).abs(),
          lessThanOrEqualTo(1),
          reason: '$name: the two regions fill the body: $measured',
        );
        switch (regime) {
          case _Regime.questionWhole:
            expect(
              (question - questionNeed).abs(),
              lessThanOrEqualTo(1),
              reason: '$name: the question has its need: $measured',
            );
            expect(
              answerNeed,
              greaterThan(answer + 1),
              reason: '$name fixture: the options overflow the rest: $measured',
            );
          case _Regime.optionsAtFloor:
            expect(
              questionNeed + answerNeed,
              greaterThan(available + cap),
              reason: '$name fixture: both overflow: $measured',
            );
            expect(
              (answer - cap).abs(),
              lessThanOrEqualTo(1),
              reason: '$name: the options keep the cap: $measured',
            );
          case _Regime.optionsWhole:
            expect(
              answerNeed,
              lessThan(cap - 1),
              reason:
                  '$name fixture: the options need less than the cap: '
                  '$measured',
            );
            expect(
              (answer - answerNeed).abs(),
              lessThanOrEqualTo(1),
              reason: '$name: the options have their need: $measured',
            );
            expect(
              questionNeed,
              greaterThan(question + 1),
              reason:
                  '$name fixture: the question overflows the rest: $measured',
            );
          case _Regime.questionAtFloor:
            expect(
              questionNeed + answerNeed,
              greaterThan(available + cap),
              reason: '$name fixture: both overflow: $measured',
            );
            expect(
              (question - cap).abs(),
              lessThanOrEqualTo(1),
              reason: '$name: the question keeps the cap: $measured',
            );
        }
        if (pinned != null) {
          expect(
            question,
            closeTo(pinned.$1, 0.01),
            reason: '$name: the question was ${pinned.$1} before: $measured',
          );
          expect(
            answer,
            closeTo(pinned.$2, 0.01),
            reason: '$name: the answer was ${pinned.$2} before: $measured',
          );
        }
      }
    },
  );
}

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_card.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/sketch.dart';
import 'package:alix_mobile/shared/inline_models.dart';
import 'package:alix_mobile/theme.dart';

// The card's own reading column, mirrored from `_cardMeasure`.
const _measure = 560.0;

const _question =
    'Which of the two clients decides the check a card is reviewed under, '
    'and what does the deck itself contribute to that decision?';

// The suite loads no fonts, so every glyph measures the same fixed width.
// This has to stay short enough to leave slack on ONE line at the narrowest
// measure under test, or it wraps, fills the column, and the assertion that
// a one-line unit keeps to its own width inside the block can no longer fail.
const _short = 'Recall flips.';
const _answer =
    'The chosen depth decides it, never the deck: Recognize is always a '
    'choice, Recall flips, and Reconstruct types or rebuilds.';

ReviewSentenceModel _sentence(String text) => ReviewSentenceModel(
  text: text,
  runs: [InlineRunModel(text: text, bold: false, italic: false, code: false)],
);

Widget _card(TextEditingController attempt) {
  final card = ReviewCardModel(
    front: _question,
    frontRuns: [
      InlineRunModel(text: _question, bold: false, italic: false, code: false),
    ],
    back: const [_short, _answer],
    backRuns: const [[], []],
    backUnits: [_sentence(_short), _sentence(_answer)],
    answerSteps: const [ReviewAnswerLineModel(backFrom: 0, backTo: 2)],
    reshaped: false,
    note: const [],
    images: const [],
    imagesBack: const [],
  );
  final state = ReviewStateModel(
    card: card,
    mode: ReviewMode.flip,
    depth: ReviewDepth.recall,
    introducing: false,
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
        revealed: true,
        revealedLines: 0,
        choice: null,
        multiChoice: null,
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

Rect _textRect(WidgetTester tester, String text) =>
    tester.getRect(find.text(text, findRichText: true));

Future<void> _pump(
  WidgetTester tester,
  TextEditingController attempt,
  Size physical,
) async {
  tester.view.physicalSize = physical;
  tester.view.devicePixelRatio = 3.0;
  await tester.pumpWidget(_card(attempt));
  await tester.pumpAndSettle();
}

void main() {
  // The device's own geometry in both orientations: portrait never reaches
  // the measure, landscape is wider than it, so the cap is exercised once.
  for (final (name, physical) in const [
    ('portrait', Size(1080, 2280)),
    ('landscape', Size(2280, 1080)),
  ]) {
    testWidgets(
      'in $name the question and every answer unit wrap on one measure',
      (tester) async {
        addTearDown(tester.view.reset);
        final attempt = TextEditingController();
        addTearDown(attempt.dispose);

        await _pump(tester, attempt, physical);

        final question = _textRect(tester, _question);
        final short = _textRect(tester, _short);
        final answer = _textRect(tester, _answer);

        expect(question.width, lessThanOrEqualTo(_measure));
        expect(answer.left, question.left, reason: 'a wrapping answer unit left edge');
        expect(answer.right, question.right, reason: 'a wrapping answer unit right edge');
        expect(
          short.left,
          question.left,
          reason: 'a one-line answer unit starts at the left edge of its block',
        );
        expect(
          short.right,
          lessThan(question.right),
          reason: 'a one-line answer unit keeps its own width inside the block',
        );
      },
    );
  }
}

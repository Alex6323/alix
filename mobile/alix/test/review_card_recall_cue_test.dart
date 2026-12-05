import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_card.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/sketch.dart';
import 'package:alix_mobile/shared/inline_models.dart';
import 'package:alix_mobile/theme.dart';

import 'support/app_fonts.dart';
import 'support/review_card_host.dart';

const _cue = ValueKey('answer-recall-cue');

InlineRunModel _run(String text) =>
    InlineRunModel(text: text, bold: false, italic: false, code: false);

class _Row {
  const _Row(
    this.name, {
    required this.shown,
    this.question = 'What ends a value?',
    this.mode = ReviewMode.flip,
    this.input = ReviewInput.type,
    this.revealed = false,
    this.introducing = false,
    this.attemptOpen = false,
    this.choices,
    this.cloze = false,
    this.questionHeight,
    this.revealedLines = 0,
  });

  final String name;
  final bool shown;
  final String question;
  final ReviewMode mode;
  final ReviewInput input;
  final bool revealed;
  final bool introducing;
  final bool attemptOpen;
  final List<String>? choices;
  final bool cloze;
  final double? questionHeight;
  final int revealedLines;
}

Widget _card(_Row row, TextEditingController attempt) {
  const answer = 'Its owner going out of scope.';
  final card = ReviewCardModel(
    front: row.question,
    frontRuns: [_run(row.question)],
    frontSteps: [
      if (row.cloze)
        ReviewFrontStepModel(
          front: 'A value is dropped.',
          frontRuns: [_run('A value is dropped.')],
        ),
    ],
    back: const [answer],
    backRuns: [
      [_run(answer)],
    ],
    backUnits: [
      ReviewSentenceModel(text: answer, runs: [_run(answer)]),
    ],
    answerSteps: const [ReviewAnswerLineModel(backFrom: 0, backTo: 1)],
    reshaped: false,
    note: const [],
    images: const [],
    imagesBack: const [],
  );
  final state = ReviewStateModel(
    card: card,
    mode: row.mode,
    depth: ReviewDepth.recall,
    input: row.input,
    introducing: row.introducing,
    choices: row.choices,
    choicesMultiple: row.choices == null ? null : false,
    keypoints: row.mode == ReviewMode.explain ? const ['the owner'] : null,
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
        revealed: row.revealed,
        revealedLines: row.revealedLines,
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
        attemptOpen: row.attemptOpen,
        attemptController: attempt,
        typedControllers: [TextEditingController()],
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

final _mediumQuestion = List.filled(12, 'ownership').join(' ');
final _sliverQuestion = List.filled(34, 'ownership').join(' ');
final _longQuestion = List.filled(90, 'ownership').join(' ');

final _rows = [
  const _Row('an unrevealed flip card', shown: true),
  const _Row('a revealed flip card', shown: false, revealed: true),
  const _Row(
    'a choice card',
    shown: false,
    mode: ReviewMode.choice,
    choices: ['scope end', 'a move'],
  ),
  const _Row(
    'a flip card that carries choices',
    shown: false,
    choices: ['scope end', 'a move'],
  ),
  const _Row('a typed check', shown: false, mode: ReviewMode.typing),
  const _Row('a line typed check', shown: false, mode: ReviewMode.typeLine),
  const _Row('a cloze card', shown: false, question: 'A value is ⍰.', cloze: true),
  const _Row('an introducing card', shown: false, introducing: true),
  const _Row(
    'an explain card with the attempt field open',
    shown: false,
    mode: ReviewMode.explain,
    attemptOpen: true,
  ),
  const _Row(
    'an explain card before the attempt field opens',
    shown: false,
    mode: ReviewMode.explain,
  ),
  const _Row(
    'a line by line card before its first line',
    shown: true,
    mode: ReviewMode.lineByLine,
  ),
  const _Row(
    'a line by line card with a line shown',
    shown: false,
    mode: ReviewMode.lineByLine,
    revealedLines: 1,
  ),
  const _Row('a draw card', shown: false, input: ReviewInput.draw),
  _Row(
    'a medium question',
    shown: true,
    question: _mediumQuestion,
    questionHeight: 220,
  ),
  _Row(
    'a question that takes the whole body',
    shown: false,
    question: _longQuestion,
    questionHeight: 607,
  ),
  _Row(
    'a question that leaves a sliver too low for the cue',
    shown: false,
    question: _sliverQuestion,
    questionHeight: 572,
  ),
];

void main() {
  setUpAll(loadAppFonts);

  for (final row in _rows) {
    testWidgets(
      'law: the recall cue stands in the answer region only while an empty '
      'one waits for a free recall, and takes no room from the question: '
      '${row.name}',
      (tester) async {
        addTearDown(tester.view.reset);
        tester.view.physicalSize = const Size(1080, 2280);
        tester.view.devicePixelRatio = 3.0;
        final attempt = TextEditingController();
        addTearDown(attempt.dispose);

        await tester.pumpWidget(_card(row, attempt));
        await tester.pumpAndSettle();

        final question = tester.getRect(
          find.byKey(const ValueKey('question-region')),
        );
        final pinned = row.questionHeight;
        if (pinned != null) {
          expect(
            question.height,
            pinned,
            reason:
                '${row.name}, question room: region ${question.height}, '
                '$pinned without the cue',
          );
        }
        final cue = find.byKey(_cue);
        expect(
          cue.evaluate().length,
          row.shown ? 1 : 0,
          reason:
              '${row.name}, presence: mode ${row.mode}, revealed '
              '${row.revealed}, introducing ${row.introducing}, attempt open '
              '${row.attemptOpen}',
        );
        if (!row.shown) return;

        final region = tester.getRect(
          find.byKey(const ValueKey('answer-region')),
        );
        final glyph = tester.getRect(cue);
        expect(
          (glyph.center - region.center).distance,
          lessThanOrEqualTo(1),
          reason: '${row.name}, centre: cue $glyph in answer region $region',
        );
        expect(
          region.top <= glyph.top && glyph.bottom <= region.bottom,
          isTrue,
          reason: '${row.name}, whole: cue $glyph inside $region',
        );
        final icon = tester.widget<Icon>(cue);
        final tokens = Theme.of(tester.element(cue)).alix;
        expect(
          (icon.icon, icon.size, icon.color),
          (
            Icons.record_voice_over_outlined,
            28.0,
            tokens.dim.withValues(alpha: 0.45),
          ),
          reason:
              '${row.name}, look: ${icon.icon} at ${icon.size} in '
              '${icon.color}, wanted 28 in ${tokens.dim} at 45%',
        );
        expect(
          find.ancestor(of: cue, matching: find.byType(GestureDetector)),
          findsNothing,
          reason: '${row.name}, touch: the cue is no tap target',
        );
      },
    );
  }

  testWidgets('renders the recall cue when ALIX_RENDER_DIR is set', (
    tester,
  ) async {
    usePhoneScreen(tester);
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    const answer = 'Its owner going out of scope.';
    final card = ReviewCardModel(
      front: 'What ends a value?',
      frontRuns: [run('What ends a value?')],
      back: const [answer],
      backRuns: [
        [run(answer)],
      ],
      backUnits: [
        sentence([run(answer)]),
      ],
      answerSteps: const [ReviewAnswerLineModel(backFrom: 0, backTo: 1)],
      reshaped: false,
      note: const [],
      images: const [],
      imagesBack: const [],
    );
    for (final (name, mode) in [
      ('flip', ReviewMode.flip),
      ('line-by-line', ReviewMode.lineByLine),
    ]) {
      await tester.pumpWidget(
        reviewCardHost(reviewState(card, mode: mode), attempt: attempt),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(_cue), findsOneWidget, reason: name);
      await renderShot(tester, '4-recall-cue-$name');
    }
  });
}

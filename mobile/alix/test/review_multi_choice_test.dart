import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_card.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/sketch.dart';
import 'package:alix_mobile/theme.dart';

ReviewCardModel _card() {
  return ReviewCardModel(
    front: 'Which are even?',
    frontRuns: const [],
    back: const ['two', 'four'],
    backRuns: const [[], []],
    backUnits: const [],
    answerSteps: const [ReviewAnswerLineModel(backFrom: 0, backTo: 1), ReviewAnswerLineModel(backFrom: 1, backTo: 2)],
    reshaped: false,
    note: const [],
    images: const [],
    imagesBack: const [],
  );
}

ReviewStateModel _state() {
  return ReviewStateModel(
    card: _card(),
    mode: ReviewMode.choice,
    depth: ReviewDepth.recall,
    introducing: false,
    choices: const ['two', 'three', 'four'],
    choicesMultiple: true,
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
}

Widget _pump({
  required ReviewMultiChoiceFeedbackModel? multiChoice,
  required Set<int> multiSelected,
  required TextEditingController attempt,
  ValueChanged<int>? onToggleChoice,
  VoidCallback? onSubmitChoices,
  ValueChanged<ReviewGrade>? onGrade,
}) {
  return MaterialApp(
    theme: alixDark(),
    home: Scaffold(
      body: ReviewCardView(
        state: _state(),
        revealed: false,
        revealedLines: 0,
        choice: null,
        multiChoice: multiChoice,
        multiSelected: multiSelected,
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
        onToggleChoice: onToggleChoice ?? (_) {},
        onSubmitChoices: onSubmitChoices ?? () {},
        onCheck: (_) {},
        onOpenAttempt: () {},
        onToggleKeypoint: (_) {},
        onReveal: () {},
        onRevealNextLine: () {},
        onIntroduce: () {},
        onGrade: onGrade ?? (_) {},
        onOpenTutor: (_) {},
        onOpenTopic: (_) {},
      ),
    ),
  );
}

void main() {
  testWidgets('a select-all card toggles picks and submits the set', (
    tester,
  ) async {
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    final toggles = <int>[];
    var submits = 0;
    await tester.pumpWidget(
      _pump(
        multiChoice: null,
        multiSelected: const {0},
        attempt: attempt,
        onToggleChoice: toggles.add,
        onSubmitChoices: () => submits++,
      ),
    );

    expect(find.text('Submit'), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey('option-2')));
    await tester.tap(find.byKey(const ValueKey('option-0')));
    expect(toggles, [2, 0], reason: 'taps toggle instead of grading');
    expect(submits, 0, reason: 'no submission before the Submit action');

    await tester.tap(find.text('Submit'));
    expect(submits, 1);
  });

  testWidgets('select-all feedback locks the options and shows the verdict', (
    tester,
  ) async {
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    final toggles = <int>[];
    await tester.pumpWidget(
      _pump(
        multiChoice: ReviewMultiChoiceFeedbackModel(
          chosen: const {1},
          correct: const {0, 2},
          passed: false,
        ),
        multiSelected: const {1},
        attempt: attempt,
        onToggleChoice: toggles.add,
      ),
    );

    expect(find.text('Submit'), findsNothing);
    expect(find.text('Continue'), findsOneWidget);

    await tester.tap(
      find.byKey(const ValueKey('option-0')),
      warnIfMissed: false,
    );
    expect(toggles, isEmpty, reason: 'feedback locks the options');
  });

  testWidgets('law: a checked option row speaks its verdict with its text, '
      'and a row without a verdict speaks its number and text only', (tester) async {
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    final handle = tester.ensureSemantics();
    const texts = ['two', 'three', 'four'];
    String spoken(int index) =>
        tester.getSemantics(find.text(texts[index])).label;

    await tester.pumpWidget(
      _pump(multiChoice: null, multiSelected: const {0, 1}, attempt: attempt),
    );
    for (final (index, text) in [(0, 'two'), (1, 'three'), (2, 'four')]) {
      expect(
        spoken(index),
        '${index + 1}\n$text',
        reason: 'before submit row $index speaks its number and text only',
      );
    }

    for (final (chosen, expected) in [
      (
        const {0, 1},
        const ['Correct\ntwo', 'Wrong\nthree', 'Correct, not picked\nfour'],
      ),
      (const {0}, const ['Correct\ntwo', '2\nthree', 'Correct, not picked\nfour']),
    ]) {
      await tester.pumpWidget(
        _pump(
          multiChoice: ReviewMultiChoiceFeedbackModel(
            chosen: chosen,
            correct: const {0, 2},
            passed: false,
          ),
          multiSelected: chosen,
          attempt: attempt,
        ),
      );
      expect(
        [for (final index in [0, 1, 2]) spoken(index)],
        expected,
        reason: 'picked $chosen, right {0, 2}: what each row speaks',
      );
    }
    handle.dispose();
  });

  testWidgets('law: after submit each option row says its verdict with a '
      'glyph in place of its number, and its text does not move', (
    tester,
  ) async {
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    final tokens = alixDark().alix;
    Finder row(int index) => find.byKey(ValueKey('option-$index'));
    Finder inRow(int index, Finder what) =>
        find.descendant(of: row(index), matching: what);
    Color border(int index) {
      final box = tester.widget<Container>(inRow(index, find.byType(Container)).first);
      return ((box.decoration! as BoxDecoration).border! as Border).top.color;
    }

    await tester.pumpWidget(
      _pump(multiChoice: null, multiSelected: const {0, 1}, attempt: attempt),
    );
    final before = [
      for (final text in ['two', 'three', 'four']) tester.getRect(find.text(text)),
    ];
    for (final index in [0, 1, 2]) {
      expect(
        tester.widget<Visibility>(inRow(index, find.byType(Visibility))).visible,
        isTrue,
        reason: 'before submit row $index shows its number',
      );
      expect(inRow(index, find.byType(Icon)), findsNothing, reason: 'before submit row $index has no glyph');
    }

    await tester.pumpWidget(
      _pump(
        multiChoice: ReviewMultiChoiceFeedbackModel(
          chosen: const {0, 1},
          correct: const {0, 2},
          passed: false,
        ),
        multiSelected: const {0, 1},
        attempt: attempt,
      ),
    );
    for (final (index, name, icon, color) in [
      (0, 'picked and right', Icons.check, tokens.good),
      (1, 'picked and wrong', Icons.close, tokens.again),
      (2, 'right but not picked', Icons.priority_high, tokens.warn),
    ]) {
      final glyph = tester.widget<Icon>(inRow(index, find.byType(Icon)));
      expect(glyph.icon, icon, reason: '$name: the glyph');
      expect(glyph.color, color, reason: '$name: the glyph colour');
      expect(border(index), color, reason: '$name: the outline colour');
      expect(
        tester.widget<Visibility>(inRow(index, find.byType(Visibility))).visible,
        isFalse,
        reason: '$name: the number is not drawn',
      );
    }
    expect(
      [for (final text in ['two', 'three', 'four']) tester.getRect(find.text(text))],
      before,
      reason: 'the option texts keep their place',
    );
  });

  testWidgets('a passed select-all set offers Next and I guessed', (
    tester,
  ) async {
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    final grades = <ReviewGrade>[];
    await tester.pumpWidget(
      _pump(
        multiChoice: ReviewMultiChoiceFeedbackModel(
          chosen: const {0, 2},
          correct: const {0, 2},
          passed: true,
        ),
        multiSelected: const {0, 2},
        attempt: attempt,
        onGrade: grades.add,
      ),
    );

    expect(find.text('Next'), findsOneWidget);
    expect(find.text('I guessed'), findsOneWidget);
    final next = tester.getCenter(find.text('Next')).dx;
    final screen = tester.getSize(find.byType(MaterialApp)).width;
    expect(
      next,
      moreOrLessEquals(screen / 2, epsilon: 0.5),
      reason: 'Next sits at the centre of the $screen wide row, found at $next',
    );
    expect(
      tester.getTopLeft(find.text('I guessed')).dx,
      greaterThan(next),
      reason: 'I guessed stands to the right of Next',
    );
    await tester.tap(find.text('Next'));
    expect(grades, [ReviewGrade.pass]);
  });
}

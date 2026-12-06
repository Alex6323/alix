import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_card.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/sketch.dart';
import 'package:alix_mobile/shared/inline_models.dart';
import 'package:alix_mobile/theme.dart';


ReviewSentenceModel _sentence(String text) => ReviewSentenceModel(
  text: text,
  runs: [InlineRunModel(text: text, bold: false, italic: false, code: false)],
);

List<String> _lines(int count, String Function(int) text) =>
    List.generate(count, (index) => text(index + 1));

Widget _card({
  required String question,
  required bool revealed,
  required List<String> answer,
  required int noteParagraphs,
  required TextEditingController attempt,
  ReviewMode mode = ReviewMode.flip,
  bool attemptOpen = false,
}) {
  final note = ReviewNoteModel(
    badge: ReviewBadge.note,
    units: [
      for (final text in _lines(
        noteParagraphs,
        (n) => 'Note paragraph $n explains one more thing the learner asked.',
      ))
        _sentence(text),
    ],
  );
  final card = ReviewCardModel(
    front: question,
    frontRuns: [
      InlineRunModel(text: question, bold: false, italic: false, code: false),
    ],
    back: answer,
    backRuns: [for (final _ in answer) const []],
    backUnits: [for (final text in answer) _sentence(text)],
    answerSteps: [ReviewAnswerLineModel(backFrom: 0, backTo: answer.length)],
    reshaped: false,
    note: [if (noteParagraphs > 0) note],
    images: const [],
    imagesBack: const [],
  );
  final state = ReviewStateModel(
    card: card,
    mode: mode,
    depth: mode == ReviewMode.explain
        ? ReviewDepth.reconstruct
        : ReviewDepth.recall,
    introducing: false,
    keypoints: mode == ReviewMode.explain ? const ['the answer'] : null,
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
        revealed: revealed,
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
        attemptOpen: attemptOpen,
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

Rect _rect(WidgetTester tester, String key) =>
    tester.getRect(find.byKey(ValueKey(key)));

bool _moreHintShown(WidgetTester tester, String regionKey) {
  final hint = tester.widget<AnimatedOpacity>(
    find.descendant(
      of: find.byKey(ValueKey(regionKey)),
      matching: find.byType(AnimatedOpacity),
    ),
  );
  return hint.opacity > 0;
}


// The test font draws every glyph as a square, so one word fills a line.
String _words(int count) =>
    List.filled(count, 'question').join(' ');

double _height(WidgetTester tester, String key) {
  final found = find.byKey(ValueKey(key));
  return found.evaluate().isEmpty ? 0 : tester.getRect(found).height;
}

enum _Regime { fits, clipped, cap, yields }

void main() {
  final longAnswer = _lines(
    40,
    (n) => 'Answer line $n keeps the explanation long enough to overflow.',
  );
  for (final (name, words, revealed, answer, paragraphs, regime) in [
    ('a long question before the reveal', 12, false, ['Short.'], 0, _Regime.fits),
    ('a question longer than the body', 400, false, ['Short.'], 0, _Regime.clipped),
    ('a long question beside a long answer', 40, true, longAnswer, 16, _Regime.cap),
    ('a long question beside a short answer', 8, true, ['Short.'], 1, _Regime.fits),
    ('a longer question beside a short answer', 20, true, ['Short.'], 1, _Regime.yields),
  ]) {
    testWidgets(
      'law: the question takes the room it needs, less what the answer '
      'needs, and never less than 38% of the body: $name',
      (tester) async {
        addTearDown(tester.view.reset);
        tester.view.physicalSize = const Size(1080, 2280);
        tester.view.devicePixelRatio = 3.0;
        final attempt = TextEditingController();
        addTearDown(attempt.dispose);

        await tester.pumpWidget(
          _card(
            question: _words(words),
            revealed: revealed,
            answer: answer,
            noteParagraphs: paragraphs,
            attempt: attempt,
          ),
        );
        await tester.pumpAndSettle();

        final body = _rect(tester, 'card-body');
        final question = _rect(tester, 'question-region');
        final need = _height(tester, 'question-content');
        final others = _height(tester, 'answer-content');
        final available = body.height - _height(tester, 'card-divider');
        final cap = body.height * 0.38;
        final floor = need < cap ? need : cap;
        final left = available - others;
        final expected = [need, left > floor ? left : floor, available]
            .reduce((a, b) => a < b ? a : b);

        expect(
          (question.height - expected).abs(),
          lessThanOrEqualTo(1),
          reason:
              '$name: question region ${question.height}, expected $expected '
              '(needs $need, others need $others, available $available, '
              'cap $cap)',
        );
        final shown = _moreHintShown(tester, 'question-region');
        switch (regime) {
          case _Regime.fits:
            expect(need, greaterThan(cap + 1),
                reason: '$name fixture: the question $need exceeds the cap $cap');
            expect((question.height - need).abs(), lessThanOrEqualTo(1),
                reason: '$name: region ${question.height} is its content $need');
            expect(shown, isFalse, reason: '$name: nothing is hidden');
          case _Regime.clipped:
            expect(need, greaterThan(available + 1),
                reason: '$name fixture: $need exceeds the body $available');
            expect(shown, isTrue, reason: '$name: the hidden rest is announced');
          case _Regime.cap:
            expect((question.height - cap).abs(), lessThanOrEqualTo(1),
                reason: '$name: region ${question.height} is the cap $cap');
            expect(shown, isTrue, reason: '$name: the hidden rest is announced');
          case _Regime.yields:
            expect(question.height, greaterThan(cap + 1),
                reason: '$name: region ${question.height} is above the cap $cap');
            expect(question.height, lessThan(need - 1),
                reason: '$name: region ${question.height} yields below $need');
            expect(shown, isTrue, reason: '$name: the hidden rest is announced');
        }
      },
    );
  }
  testWidgets(
    'law: the next card on the same screen gets the room its own question needs',
    (tester) async {
      addTearDown(tester.view.reset);
      tester.view.physicalSize = const Size(1080, 2280);
      tester.view.devicePixelRatio = 3.0;
      final attempt = TextEditingController();
      addTearDown(attempt.dispose);

      for (final (step, words) in [
        ('a short first card', 2),
        ('a longer second card', 12),
        ('a short third card', 3),
      ]) {
        await tester.pumpWidget(
          _card(
            question: _words(words),
            revealed: false,
            answer: ['Short.'],
            noteParagraphs: 0,
            attempt: attempt,
          ),
        );
        await tester.pumpAndSettle();
        final region = _rect(tester, 'question-region').height;
        final need = _height(tester, 'question-content');
        expect(
          (region - need).abs(),
          lessThanOrEqualTo(1),
          reason: '$step: question region $region, its content needs $need',
        );
      }
    },
  );

  testWidgets(
    'law: a typed attempt gaining lines takes room back from the question',
    (tester) async {
      addTearDown(tester.view.reset);
      tester.view.physicalSize = const Size(1080, 2280);
      tester.view.devicePixelRatio = 3.0;
      final attempt = TextEditingController();
      addTearDown(attempt.dispose);

      await tester.pumpWidget(
        _card(
          question: _words(40),
          revealed: false,
          answer: const ['Short.'],
          noteParagraphs: 0,
          attempt: attempt,
          mode: ReviewMode.explain,
          attemptOpen: true,
        ),
      );
      await tester.pumpAndSettle();
      final fieldBefore = tester.getSize(find.byType(TextField)).height;
      final questionBefore = _rect(tester, 'question-region').height;
      final answerBefore = _rect(tester, 'answer-region').height;

      await tester.enterText(
        find.byType(TextField),
        'first line\nsecond line\nthird line\nfourth line\nfifth line',
      );
      await tester.pumpAndSettle();

      final fieldAfter = tester.getSize(find.byType(TextField)).height;
      final questionAfter = _rect(tester, 'question-region').height;
      final answerAfter = _rect(tester, 'answer-region').height;
      expect(
        fieldAfter,
        greaterThan(fieldBefore + 1),
        reason:
            'the attempt field grows from its two-line height toward its '
            'five-line maximum: before=$fieldBefore after=$fieldAfter',
      );
      expect(
        answerAfter,
        greaterThan(answerBefore + 1),
        reason:
            'the field grew from $fieldBefore to $fieldAfter, so its viewport '
            'needs more of the shared body than before: '
            'before=$answerBefore after=$answerAfter',
      );
      expect(
        questionAfter,
        lessThan(questionBefore - 1),
        reason:
            'the question yields the attempt that room: '
            'before=$questionBefore after=$questionAfter',
      );
    },
  );
}

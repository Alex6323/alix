import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_bottom_bar.dart';
import 'package:alix_mobile/review/review_card.dart'
    show ReviewChip, ReviewChipKind;
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review_screen.dart';
import 'package:alix_mobile/src/rust/api/review.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/theme.dart';
import 'package:alix_mobile/walk_screen.dart';

import 'support/app_fonts.dart';
import 'support/deck_fixture.dart';
import 'support/review_card_host.dart';

const _trio = ['Missed it', 'Partly', 'Got it'];

const _deck =
    '## Which trait lets a type be duplicated by a plain assignment?\n'
    '> [!TIP]\n'
    '> It is a marker trait.\n\n'
    '---\n'
    'Copy\n'
    '> [!NOTE]\n'
    '> A Copy type is duplicated bit by bit.\n'
    '\n'
    '## Which trait runs code when a value goes out of scope?\n'
    '> [!TIP]\n'
    '> Its one method is called for you.\n\n'
    '---\n'
    'Drop\n';

ReviewCardModel _card() => ReviewCardModel(
  front: 'Which trait runs code when a value goes out of scope?',
  frontRuns: [run('Which trait runs code when a value goes out of scope?')],
  back: const ['Drop'],
  backRuns: const [[]],
  backUnits: const [],
  answerSteps: const [ReviewAnswerLineModel(backFrom: 0, backTo: 1)],
  reshaped: false,
  note: const [],
  images: const [],
  imagesBack: const [],
);

enum _Surface { review, walk }

void main() {
  setUpAll(() async {
    await RustLib.init();
    await loadAppFonts();
  });

  Finder chip(String label) => find.widgetWithText(ReviewChip, label);
  final next = chip('Next').hitTestable();

  List<String> picked(WidgetTester tester) => [
    for (final chip in tester.widgetList<ReviewChip>(find.byType(ReviewChip)))
      if (const [
        ReviewChipKind.failedVerdict,
        ReviewChipKind.partialVerdict,
        ReviewChipKind.passedVerdict,
      ].contains(chip.kind))
        chip.label,
  ];

  List<bool> bar(WidgetTester tester) => [
    for (final slot
        in tester.widget<ReviewBottomBar>(find.byType(ReviewBottomBar)).slots)
      slot.enabled,
  ];

  final rows = <(String, Widget Function(TextEditingController, List<ReviewGrade>, int))>[
    (
      'a revealed plain card',
      (attempt, grades, served) => reviewCardHost(
        reviewState(_card()),
        attempt: attempt,
        revealed: true,
        served: served,
        onGrade: grades.add,
      ),
    ),
    (
      'a line-by-line card with its last line revealed',
      (attempt, grades, served) => reviewCardHost(
        reviewState(_card(), mode: ReviewMode.lineByLine),
        attempt: attempt,
        revealedLines: 1,
        served: served,
        onGrade: grades.add,
      ),
    ),
    (
      'a checked typed card',
      (attempt, grades, served) => reviewCardHost(
        reviewState(_card(), mode: ReviewMode.typing),
        attempt: attempt,
        checkFeedback: ReviewCheckFeedbackModel(
          results: const [
            ReviewTypedResultModel(
              input: 'Drop',
              expected: 'Drop',
              passed: true,
            ),
          ],
          passed: true,
        ),
        served: served,
        onGrade: grades.add,
      ),
    ),
  ];

  for (final (row, host) in rows) {
    testWidgets('$row: the bar is off until a grade is picked, a pick sends '
        'nothing and can be changed, and Next sends the pick', (tester) async {
      usePhoneScreen(tester);
      final attempt = TextEditingController();
      addTearDown(attempt.dispose);
      final grades = <ReviewGrade>[];
      await tester.pumpWidget(host(attempt, grades, 0));

      expect(
        [picked(tester), next.evaluate().length, bar(tester)],
        [
          <String>[],
          0,
          [false],
        ],
        reason: '$row, answer shown: no pick, no Next, the bar is off',
      );

      await tester.tap(chip('Partly'));
      await tester.pump();
      expect(
        [grades, picked(tester), next.evaluate().length, bar(tester)],
        [
          <ReviewGrade>[],
          ['Partly'],
          1,
          [true],
        ],
        reason: '$row, tap on Partly: picked, nothing sent, Next, bar live',
      );

      await tester.tap(chip('Missed it'));
      await tester.pump();
      expect(
        [grades, picked(tester)],
        [
          <ReviewGrade>[],
          ['Missed it'],
        ],
        reason: '$row, tap on Missed it: the pick moves, nothing sent',
      );

      await tester.tap(next);
      await tester.pump();
      expect(grades, [ReviewGrade.fail], reason: '$row, Next: the pick is sent');

      await tester.pumpWidget(host(attempt, grades, 1));
      expect(
        [picked(tester), next.evaluate().length, bar(tester)],
        [
          <String>[],
          0,
          [false],
        ],
        reason: '$row, next served card: no pick carried over',
      );
    });
  }

  testWidgets('after a hint the dimmed Got it cannot be picked', (
    tester,
  ) async {
    usePhoneScreen(tester);
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    final grades = <ReviewGrade>[];
    await tester.pumpWidget(
      reviewCardHost(
        reviewState(_card()),
        attempt: attempt,
        revealed: true,
        hintOpened: true,
        onGrade: grades.add,
      ),
    );
    await tester.tap(chip('Got it'));
    await tester.pump();
    expect(
      [grades, picked(tester), next.evaluate().length, bar(tester)],
      [
        <ReviewGrade>[],
        <String>[],
        0,
        [false],
      ],
      reason: 'tap on the dimmed Got it: no pick, no Next, the bar stays off',
    );
    await tester.tap(chip('Partly'));
    await tester.pump();
    await tester.tap(next);
    await tester.pump();
    expect(grades, [ReviewGrade.partial], reason: 'Partly, then Next');
  });

  testWidgets('a Recognize reveal keeps its two grades, which grade at once '
      'beside a live bar', (tester) async {
    usePhoneScreen(tester);
    final attempt = TextEditingController();
    addTearDown(attempt.dispose);
    final grades = <ReviewGrade>[];
    await tester.pumpWidget(
      reviewCardHost(
        reviewState(_card(), depth: ReviewDepth.recognize),
        attempt: attempt,
        revealed: true,
        onGrade: grades.add,
      ),
    );
    expect(bar(tester), [true], reason: 'answer shown: the bar is live');
    await tester.tap(chip('Knew it'));
    await tester.pump();
    expect(grades, [ReviewGrade.pass], reason: 'Knew it grades at once');
  });

  Directory temp(String name) {
    final dir = Directory.systemTemp.createTempSync('alix-grade-next-$name-');
    addTearDown(() {
      if (dir.existsSync()) dir.deleteSync(recursive: true);
    });
    return dir;
  }

  for (final surface in _Surface.values) {
    testWidgets('${surface.name}: a picked grade keeps the card until Next, '
        'which serves the next one', (tester) async {
      final at = surface.name;
      usePhoneScreen(tester);
      final root = temp(at);
      final path = '${root.path}/facts.md';
      writeTestDeck(path, _deck);
      if (surface == _Surface.review) {
        final then = BigInt.from(
          DateTime.now().millisecondsSinceEpoch -
              const Duration(minutes: 10).inMilliseconds,
        );
        final session = ReviewSession.open(
          deckPath: path,
          rootDir: root.path,
          nowMs: then,
        );
        while (session.state(nowMs: then).introducing) {
          session.introduce(nowMs: then);
        }
      }
      await tester.pumpWidget(
        RepaintBoundary(
          key: const ValueKey('shot'),
          child: MaterialApp(
            debugShowCheckedModeBanner: false,
            theme: alixDark(),
            home: switch (surface) {
              _Surface.review => ReviewScreen(
                key: ValueKey(root.path),
                deckPath: path,
                rootDir: root.path,
                depth: ReviewDepth.recall,
                supportDir: temp('support'),
              ),
              _Surface.walk => WalkScreen(
                key: ValueKey(root.path),
                deckPath: path,
                rootDir: root.path,
                supportDir: temp('support'),
              ),
            },
          ),
        ),
      );
      await tester.pumpAndSettle();
      final question = find.textContaining('Which trait', findRichText: true);
      String shown() =>
          tester.widget<RichText>(question.first).text.toPlainText();
      List<String> grades() => [
        for (final label in _trio)
          if (chip(label).hitTestable().evaluate().isNotEmpty) label,
      ];

      Future<String> reveal({required bool hint}) async {
        if (hint) {
          await tester.tap(find.byKey(const ValueKey('bar-hint')));
          await tester.pumpAndSettle();
          await tester.tap(find.byKey(const ValueKey('topic-sheet-close')));
          await tester.pumpAndSettle();
        }
        await tester.tap(find.text('Reveal'));
        await tester.pumpAndSettle();
        return shown();
      }

      final first = await reveal(hint: false);
      expect(
        [grades(), next.evaluate().length, bar(tester).contains(true)],
        [_trio, 0, false],
        reason: '$at, first card revealed: the trio alone is live',
      );
      await renderShot(tester, '3-1-revealed-bar-off-$at');

      await tester.tap(chip('Got it'));
      await tester.pumpAndSettle(const Duration(seconds: 5));
      expect(
        [shown(), picked(tester), next.evaluate().length],
        [
          first,
          ['Got it'],
          1,
        ],
        reason: '$at, Got it picked: the same card, the pick shown, Next',
      );
      expect(
        tester
            .widget<ReviewBottomBar>(find.byType(ReviewBottomBar))
            .slots
            .where((slot) => slot.enabled)
            .map((slot) => slot.item),
        containsAll([ReviewBarItem.hide]),
        reason: '$at, Got it picked: the bar is live',
      );
      await renderShot(tester, '3-2-picked-next-bar-live-$at');

      await tester.tap(next);
      await tester.pumpAndSettle(const Duration(seconds: 5));
      expect(
        [find.text('Reveal').evaluate().length, picked(tester)],
        [1, <String>[]],
        reason: '$at, Next: the next card waits for its reveal, no pick',
      );
      final second = await reveal(hint: true);
      expect(second, isNot(first), reason: '$at, Next: another card is shown');
      expect(
        [grades(), next.evaluate().length, bar(tester).contains(true)],
        [_trio, 0, false],
        reason: '$at, second card revealed after a hint: trio, bar off',
      );
      await renderShot(tester, '3-3-hint-opened-revealed-$at');
      await tester.tap(chip('Partly'));
      await tester.pumpAndSettle();
      await renderShot(tester, '3-4-hint-opened-picked-$at');
    });
  }
}

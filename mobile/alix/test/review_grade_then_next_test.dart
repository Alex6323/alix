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

  List<String> grades(WidgetTester tester) => [
    for (final label in _trio)
      if (chip(label).hitTestable().evaluate().isNotEmpty) label,
  ];

  void expectNextAlone(WidgetTester tester, String at) {
    final chips = tester.widgetList<ReviewChip>(find.byType(ReviewChip));
    expect(
      [for (final chip in chips) (chip.label, chip.kind, chip.dense)],
      [('Next', ReviewChipKind.primary, false)],
      reason: '$at: Next alone, drawn as the primary action',
    );
    final screen = tester.getRect(find.byType(MaterialApp));
    expect(
      (tester.getRect(next).center.dx - screen.center.dx).abs(),
      lessThanOrEqualTo(1),
      reason: '$at: Next ${tester.getRect(next)} sits on the centre',
    );
  }

  final tools = find.byType(ReviewBottomBar);
  final gradeBar = find.byKey(const ValueKey('grade-bar'));

  /// The tools' enabledness, or null while the grades hold the bar.
  List<bool>? bar(WidgetTester tester) => tools.evaluate().isEmpty
      ? null
      : [for (final slot in tester.widget<ReviewBottomBar>(tools).slots) slot.enabled];

  void expectGradesInBar(WidgetTester tester, String at) {
    final screen = tester.getRect(find.byType(MaterialApp));
    final box = tester.getRect(gradeBar);
    expect(
      [box.left, box.right, box.bottom, box.height],
      [screen.left, screen.right, screen.bottom, 64],
      reason: '$at: the grades hold the bottom bar\'s box, $box',
    );
    final cells = [for (final label in _trio) tester.getRect(chip(label))];
    expect(
      [for (final cell in cells) (cell.width, cell.height)],
      List.filled(3, (104.0, 48.0)),
      reason: '$at: three equal cells, $cells',
    );
    expect(
      [cells.first.left, cells.last.right, cells[1].left - cells[0].right],
      [16, screen.right - 16, 8],
      reason: '$at: a 16 px gutter and 8 px gaps, $cells',
    );
    for (final cell in cells) {
      expect(
        cell.center.dy,
        box.center.dy,
        reason: '$at: a cell is centred in the bar, $cell in $box',
      );
    }
  }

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
    testWidgets('$row: the grades hold the bar until one is picked, a pick sends '
        'nothing and leaves Next alone above the tools, and Next sends the pick', (
      tester,
    ) async {
      usePhoneScreen(tester);
      final attempt = TextEditingController();
      addTearDown(attempt.dispose);
      final sent = <ReviewGrade>[];
      await tester.pumpWidget(host(attempt, sent, 0));

      expect(
        [grades(tester), next.evaluate().length, bar(tester)],
        [_trio, 0, null],
        reason: '$row, answer shown: the trio, no Next, no tools',
      );
      expectGradesInBar(tester, '$row, answer shown');

      await tester.tap(chip('Partly'));
      await tester.pump();
      expect(
        [sent, grades(tester), bar(tester)],
        [
          <ReviewGrade>[],
          <String>[],
          [true],
        ],
        reason: '$row, tap on Partly: nothing sent, the grades gone, bar live',
      );
      expectNextAlone(tester, '$row, tap on Partly');
      expect(
        [gradeBar.evaluate().length, tester.getRect(tools).top - tester.getRect(next).bottom],
        [0, 12],
        reason: '$row, tap on Partly: Next stands above the tools',
      );
      await renderShot(tester, '2-next-alone-${row.replaceAll(' ', '-')}');

      await tester.tap(next);
      await tester.pump();
      expect(sent, [ReviewGrade.partial], reason: '$row, Next: the pick is sent');

      await tester.pumpWidget(host(attempt, sent, 1));
      expect(
        [grades(tester), next.evaluate().length, bar(tester)],
        [_trio, 0, null],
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
      [grades, _trio.map((label) => chip(label).evaluate().length).toList(), next.evaluate().length, bar(tester)],
      [
        <ReviewGrade>[],
        [1, 1, 1],
        0,
        null,
      ],
      reason: 'tap on the dimmed Got it: no pick, no Next, the grades stay',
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
        [grades(tester), next.evaluate().length, bar(tester)],
        [_trio, 0, null],
        reason: '$at, first card revealed: the trio holds the bar',
      );
      await renderShot(tester, '2-1-revealed-bar-off-$at');

      await tester.tap(chip('Got it'));
      await tester.pumpAndSettle(const Duration(seconds: 5));
      expect(
        [shown(), grades(tester)],
        [first, <String>[]],
        reason: '$at, Got it picked: the same card, the grades gone',
      );
      expectNextAlone(tester, '$at, Got it picked');
      expect(
        tester
            .widget<ReviewBottomBar>(find.byType(ReviewBottomBar))
            .slots
            .where((slot) => slot.enabled)
            .map((slot) => slot.item),
        containsAll([ReviewBarItem.hide]),
        reason: '$at, Got it picked: the bar is live',
      );
      await renderShot(tester, '2-2-picked-next-bar-live-$at');

      await tester.tap(next);
      await tester.pumpAndSettle(const Duration(seconds: 5));
      expect(
        [find.text('Reveal').evaluate().length, next.evaluate().length],
        [1, 0],
        reason: '$at, Next: the next card waits for its reveal, no pick',
      );
      final second = await reveal(hint: true);
      expect(second, isNot(first), reason: '$at, Next: another card is shown');
      expect(
        [grades(tester), next.evaluate().length, bar(tester)],
        [_trio, 0, null],
        reason: '$at, second card revealed after a hint: the trio holds the bar',
      );
      await renderShot(tester, '2-3-hint-opened-revealed-$at');
      await tester.tap(chip('Partly'));
      await tester.pumpAndSettle();
      await renderShot(tester, '2-4-hint-opened-picked-$at');
    });
  }
}

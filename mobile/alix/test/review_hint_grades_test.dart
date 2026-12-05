// The core records a top grade as the middle one once a hint was opened on
// the card, so the grade row shows the top grade switched off then, and a
// tap on it says why. Driven through the real ReviewScreen and WalkScreen on
// the real core.
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_card.dart' show ReviewChip;
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review_screen.dart';
import 'package:alix_mobile/src/rust/api/review.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/theme.dart';
import 'package:alix_mobile/walk_screen.dart';

import 'support/app_fonts.dart';
import 'support/deck_fixture.dart';
import 'support/review_card_host.dart' show renderShot;

const _reason = 'A hint was opened, so the top grade is off for this card.';

const _deck =
    '## Which trait lets a type be duplicated by a plain assignment?\n'
    '> [!TIP]\n'
    '> It is a marker trait.\n\n'
    '---\n'
    'Copy\n'
    '\n'
    '## Which trait runs code when a value goes out of scope?\n'
    '> [!TIP]\n'
    '> Its one method is called for you.\n\n'
    '---\n'
    'Drop\n';

enum _Surface { review, walk }

void main() {
  setUpAll(() async {
    await RustLib.init();
    await loadAppFonts();
  });

  Directory temp(String name) {
    final dir = Directory.systemTemp.createTempSync('alix-hint-grades-$name-');
    addTearDown(() {
      if (dir.existsSync()) dir.deleteSync(recursive: true);
    });
    return dir;
  }

  List<String> grades(WidgetTester tester) => [
    for (final chip in tester.widgetList<ReviewChip>(
      find.byType(ReviewChip).hitTestable(),
    ))
      chip.label,
  ];

  for (final surface in _Surface.values) {
    testWidgets('${surface.name}: after a hint Got it stays in its place '
        'switched off, a tap on it says why and grades nothing, and the next '
        'card offers all three again', (tester) async {
      final at = surface.name;
      tester.view.physicalSize = const Size(1080, 2280);
      tester.view.devicePixelRatio = 3;
      addTearDown(tester.view.reset);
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

      final gotIt = find.widgetWithText(ReviewChip, 'Got it');
      double strength() => tester
          .widgetList<Opacity>(
            find.descendant(of: gotIt, matching: find.byType(Opacity)),
          )
          .fold(1, (strength, opacity) => strength * opacity.opacity);

      await tester.tap(find.byKey(const ValueKey('bar-hint')));
      await tester.pumpAndSettle();
      expect(
        find.byKey(const ValueKey('hint-sheet-title')),
        findsOneWidget,
        reason: '$at, first card: the hint sheet opened',
      );
      await tester.tap(find.byKey(const ValueKey('topic-sheet-close')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Reveal'));
      await tester.pumpAndSettle();
      expect(
        grades(tester),
        ['Missed it', 'Partly', 'Got it'],
        reason: '$at, first card, hint opened: Got it keeps its place',
      );
      expect(
        strength(),
        lessThan(0.6),
        reason: '$at, first card, hint opened: Got it is dimmed',
      );
      final handle = tester.ensureSemantics();
      expect(
        tester.getSemantics(gotIt),
        matchesSemantics(
          label: 'Got it',
          hint: _reason,
          isButton: true,
          hasEnabledState: true,
          isEnabled: false,
        ),
        reason: '$at, first card, hint opened: announced as off, with why',
      );
      handle.dispose();
      final question = find.textContaining('Which trait', findRichText: true);
      String shown() =>
          tester.widget<RichText>(question.first).text.toPlainText();
      final asked = shown();

      await tester.tap(gotIt);
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 750));
      expect(
        find.descendant(
          of: find.byType(SnackBar),
          matching: find.text(_reason),
        ),
        findsOneWidget,
        reason: '$at, tap on the dimmed Got it: the message shows',
      );
      expect(
        [...grades(tester), shown()],
        ['Missed it', 'Partly', 'Got it', asked],
        reason: '$at, tap on the dimmed Got it: the card is not graded',
      );
      await renderShot(tester, '6-got-it-off-$at');

      await tester.tap(find.text('Partly'));
      await tester.pumpAndSettle(const Duration(seconds: 5));
      await tester.tap(find.text('Next'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Reveal'));
      await tester.pumpAndSettle();
      expect(
        [...grades(tester), strength()],
        ['Missed it', 'Partly', 'Got it', 1.0],
        reason: '$at, next card, no hint opened: Got it is on again',
      );
      await tester.tap(gotIt);
      await tester.pumpAndSettle();
      expect(
        find.text(_reason),
        findsNothing,
        reason: '$at, next card: Got it is picked and says nothing',
      );
      await tester.tap(find.text('Next'));
      await tester.pumpAndSettle();
      expect(gotIt, findsNothing, reason: '$at, next card: Next grades it');
    });
  }
}

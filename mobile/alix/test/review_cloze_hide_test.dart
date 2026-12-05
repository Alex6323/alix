// Hide on a card whose answer shows inside its question (a cloze card): no
// sheet, the blanks go back to how they looked before the answer, and the
// Hide glyph or a tap on the card brings the answer back. Driven through the
// real ReviewScreen and WalkScreen on the real core.
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review_screen.dart';
import 'package:alix_mobile/shared/blank_pill.dart';
import 'package:alix_mobile/src/rust/api/review.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/theme.dart';
import 'package:alix_mobile/walk_screen.dart';

import 'support/app_fonts.dart';
import 'support/deck_fixture.dart';

const _clozeDeck =
    '## Ownership\n'
    'A value is dropped when its owner goes out of scope.\n'
    '<!-- blank: span hidden="dropped" -->\n'
    '\n'
    '## Borrowing\n'
    'A reference is borrowed and never owned.\n'
    '<!-- blank: span hidden="borrowed" -->\n';

const _plainDeck = '## What ends a value?\nIts owner going out of scope.\n';

const _words = ['dropped', 'borrowed'];

enum _Surface { review, walk }

void main() {
  setUpAll(() async {
    await RustLib.init();
    await loadAppFonts();
  });

  Directory temp(String name) {
    final dir = Directory.systemTemp.createTempSync('alix-cloze-hide-$name-');
    addTearDown(() {
      if (dir.existsSync()) dir.deleteSync(recursive: true);
    });
    return dir;
  }

  Future<void> pumpSurface(
    WidgetTester tester,
    _Surface surface,
    String deck,
  ) async {
    tester.view.physicalSize = const Size(1080, 2280);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final root = temp(surface.name);
    final path = '${root.path}/facts.md';
    writeTestDeck(path, deck);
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
      MaterialApp(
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
    );
    await tester.pumpAndSettle();
  }

  int askedBlanks(WidgetTester tester) => tester
      .widgetList<BlankPill>(find.byType(BlankPill))
      .where((pill) => pill.asked)
      .length;

  String? shownWord() {
    for (final word in _words) {
      if (find.textContaining(word, findRichText: true).evaluate().isNotEmpty) {
        return word;
      }
    }
    return null;
  }

  final hide = find.byKey(const ValueKey('bar-hide'));
  final sheet = find.byKey(const ValueKey('hide-sheet'));
  final body = find.byKey(const ValueKey('card-body'));

  for (final surface in _Surface.values) {
    testWidgets(
      '${surface.name}: Hide on a revealed cloze card puts its blanks back, '
      'and the glyph or a tap on the card fills them again',
      (tester) async {
        final at = surface.name;
        await pumpSurface(tester, surface, _clozeDeck);
        final blanksBefore = askedBlanks(tester);
        expect(
          (blanksBefore, shownWord()),
          (1, null),
          reason: '$at before the answer: one asked blank and no answer word',
        );
        await tester.tap(find.text('Reveal'));
        await tester.pumpAndSettle();
        final word = shownWord();
        expect(
          (askedBlanks(tester), word != null),
          (0, true),
          reason: '$at revealed: the blank is filled with its word, got $word',
        );
        final rest = find.textContaining(
          word == 'dropped' ? 'when its owner' : 'and never owned',
          findRichText: true,
        );
        final grades = find.text('Got it');
        expect(grades, findsOneWidget, reason: '$at revealed: the grades show');
        await tester.tap(grades);
        await tester.pumpAndSettle();
        final nextChip = find.text('Next');

        Future<void> expectHidden(String step) async {
          expect(sheet, findsNothing, reason: '$at $step: no sheet opens');
          expect(
            (askedBlanks(tester), shownWord()),
            (blanksBefore, null),
            reason:
                '$at $step: the blank looks as before the answer and "$word" '
                'is gone',
          );
          expect(rest, findsOneWidget, reason: '$at $step: the sentence stays');
          expect(
            find.byType(TextField),
            findsNothing,
            reason: '$at $step: no input field',
          );
          expect(nextChip, findsOneWidget, reason: '$at $step: Next stays');
          expect(hide, findsOneWidget, reason: '$at $step: the bar stays');
        }

        void expectShown(String step) {
          expect(
            (askedBlanks(tester), shownWord()),
            (0, word),
            reason: '$at $step: the blank is filled with "$word" again',
          );
        }

        await tester.tap(hide);
        await tester.pumpAndSettle();
        await expectHidden('after Hide');

        await tester.tap(hide);
        await tester.pumpAndSettle();
        expectShown('after a second Hide');

        await tester.tap(hide);
        await tester.pumpAndSettle();
        await expectHidden('after a third Hide');
        await tester.tapAt(tester.getRect(body).center);
        await tester.pumpAndSettle();
        expectShown('after a tap on the card');

        await tester.tap(hide);
        await tester.pumpAndSettle();
        await expectHidden('before grading');
        await tester.tap(nextChip);
        await tester.pumpAndSettle();
        expect(
          (askedBlanks(tester), shownWord()),
          (1, null),
          reason: '$at next card: served unanswered',
        );
        await tester.tap(find.text('Reveal'));
        await tester.pumpAndSettle();
        final next = shownWord();
        expect(
          (askedBlanks(tester), next != null, next != word),
          (0, true, true),
          reason:
              '$at next card: revealed with its blank filled (got $next after '
              '$word), not still hidden',
        );
      },
    );

    testWidgets('${surface.name}: Hide on a plain card still opens the sheet', (
      tester,
    ) async {
      await pumpSurface(tester, surface, _plainDeck);
      await tester.tap(find.text('Reveal'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Got it'));
      await tester.pumpAndSettle();
      await tester.tap(hide);
      await tester.pumpAndSettle();
      expect(
        sheet,
        findsOneWidget,
        reason: '${surface.name}: a plain card keeps the Hide sheet',
      );
    });
  }
}

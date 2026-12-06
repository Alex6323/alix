import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_bottom_bar.dart';
import 'package:alix_mobile/review/review_card.dart' show ReviewChip;
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review_screen.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/theme.dart';
import 'package:alix_mobile/walk_screen.dart';

import 'support/app_fonts.dart';
import 'support/deck_fixture.dart';
import 'support/review_card_host.dart';

const _heading = 'Capitals';
const _short = 'Where the government sits.';
const _first = 'capital of italy?';
const _second = 'capital of spain?';

String _deck(String prose) =>
    '# $_heading\n$prose\n\n'
    '## $_first\nRome\n\n'
    '## $_second\nMadrid\n';

enum _Surface { review, walk }

void main() {
  setUpAll(() async {
    await RustLib.init();
    await loadAppFonts();
  });

  final page = find.byKey(const ValueKey('topic-page'));
  final sheetTitle = find.byKey(const ValueKey('topic-sheet-title'));
  final next = find.widgetWithText(ReviewChip, 'Next');
  Finder shown(String text) => find.textContaining(text, findRichText: true);
  Finder chip(String label) => find.widgetWithText(ReviewChip, label);

  Directory temp(String name) {
    final dir = Directory.systemTemp.createTempSync('alix-topic-page-$name-');
    addTearDown(() {
      if (dir.existsSync()) dir.deleteSync(recursive: true);
    });
    return dir;
  }

  Future<void> pump(WidgetTester tester, _Surface surface, String deck) async {
    usePhoneScreen(tester);
    final root = temp(surface.name);
    final path = '${root.path}/facts.md';
    writeTestDeck(path, deck);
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
  }

  Future<void> tap(WidgetTester tester, Finder target) async {
    await tester.tap(target);
    await tester.pumpAndSettle();
  }

  Future<void> finishCard(WidgetTester tester, _Surface surface) async {
    await tap(tester, chip('Reveal'));
    switch (surface) {
      case _Surface.review:
        await tap(tester, chip('Seen'));
      case _Surface.walk:
        await tap(tester, chip('Got it'));
        await tap(tester, next);
    }
  }

  void expectPage(WidgetTester tester, String at, String prose) {
    expect(page, findsOneWidget, reason: '$at: the topic page shows');
    expect(
      [
        find.descendant(of: page, matching: shown(_heading)).evaluate().length,
        find.descendant(of: page, matching: shown(prose)).evaluate().length,
        shown(_first).evaluate().length,
        chip('Reveal').evaluate().length,
        sheetTitle.evaluate().length,
      ],
      [1, 1, 0, 0, 0],
      reason: '$at: heading and prose on the page, no card, no sheet',
    );
    expect(
      tester.widget<ReviewBottomBar>(find.byType(ReviewBottomBar)).slots,
      isEmpty,
      reason: '$at: the bottom bar is empty',
    );
    final bar = tester.getRect(find.byType(ReviewBottomBar));
    final screen = tester.getRect(find.byType(MaterialApp));
    expect(
      [bar.bottom, bar.height],
      [screen.bottom, 64],
      reason: '$at: the empty bar keeps its place and height, $bar',
    );
    final button = tester.getRect(next);
    expect(
      [(button.center.dx - screen.center.dx).abs() <= 1, bar.top - button.bottom],
      [true, 12],
      reason: '$at: Next is centred above the bar, $button',
    );
  }

  void expectCard(WidgetTester tester, String at, String question) {
    expect(
      [
        page.evaluate().length,
        shown(question).evaluate().length,
        chip('Reveal').evaluate().length,
        sheetTitle.evaluate().length,
      ],
      [0, 1, 1, 0],
      reason: '$at: the card "$question" waits for its reveal, no page, no sheet',
    );
  }

  for (final surface in _Surface.values) {
    final at = surface.name;

    testWidgets('$at: a topic is met as a page once; Next shows the card that '
        'waited, and the topic\'s next card comes without it', (tester) async {
      await pump(tester, surface, _deck(_short));
      expectPage(tester, '$at, first contact', _short);
      await renderShot(tester, 'topic-page-short-$at');

      await tap(tester, next);
      expectCard(tester, '$at, Next', _first);
      expect(
        tester.widget<ReviewBottomBar>(find.byType(ReviewBottomBar)).slots.first.item,
        ReviewBarItem.context,
        reason: '$at, Next: the card\'s bar offers Context',
      );
      await tap(tester, find.byKey(const ValueKey('bar-context')));
      expect(sheetTitle, findsOneWidget, reason: '$at: Context still opens the sheet');
      await tap(tester, find.byKey(const ValueKey('topic-sheet-close')));

      await finishCard(tester, surface);
      expectCard(tester, '$at, second card of the topic', _second);
    });

    testWidgets('$at: Next is off until the prose was scrolled to its end, '
        'and stays on after', (tester) async {
      final prose = [
        for (var n = 1; n <= 40; n++) 'Line $n of where the government sits.',
      ].join('\n\n');
      await pump(tester, surface, _deck(prose));
      expectPage(tester, '$at, first contact', 'Line 1 of');
      await renderShot(tester, 'topic-page-long-top-$at');

      await tester.tap(next, warnIfMissed: false);
      await tester.pumpAndSettle();
      expect(page, findsOneWidget, reason: '$at, tap on the off Next: the page stays');

      final region = find.descendant(
        of: page,
        matching: find.byKey(const ValueKey('answer-region')),
      );
      await tester.drag(region, const Offset(0, -20000));
      await tester.pumpAndSettle();
      await renderShot(tester, 'topic-page-long-end-$at');
      await tester.drag(region, const Offset(0, 300));
      await tester.pumpAndSettle();

      await tap(tester, next);
      expectCard(tester, '$at, Next after reading and scrolling back', _first);
    });
  }
}

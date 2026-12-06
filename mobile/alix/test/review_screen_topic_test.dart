// The topic affordance on the phone: a card with a topic carries no
// heading on its face; the Context glyph opens the topic in a bottom
// sheet, and the sitting's first introduction from a topic shows the
// topic as a page in the card's place, once. A topic-less card has no
// tap target. No pairing
// and no server are involved: the topic rides in the deck. ReviewScreen
// calls the real bridge, so RustLib.init() is required.
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_card.dart'
    show ReviewChip, ReviewHelpMode, ReviewHelpSheet, TopicSheet;
import 'package:alix_mobile/shared/inline_models.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review_screen.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/theme.dart';

import 'support/deck_fixture.dart';

const _heading = 'Vehicle safety';
const _prose = 'Applies on public roads.';

void main() {
  setUpAll(() async => RustLib.init());

  Directory tempSupport() {
    final dir = Directory.systemTemp.createTempSync('alix-topic-support-');
    addTearDown(() {
      if (dir.existsSync()) dir.deleteSync(recursive: true);
    });
    return dir;
  }

  Directory deckRoot(String deck) {
    final root = Directory.systemTemp.createTempSync('alix-topic-decks-');
    writeTestDeck('${root.path}/facts.md', deck);
    addTearDown(() => root.deleteSync(recursive: true));
    return root;
  }

  Future<void> pumpReview(WidgetTester tester, String deck) async {
    final root = deckRoot(deck);
    await tester.pumpWidget(
      MaterialApp(
        theme: alixDark(),
        home: ReviewScreen(
          deckPath: '${root.path}/facts.md',
          rootDir: root.path,
          depth: ReviewDepth.recall,
          supportDir: tempSupport(),
        ),
      ),
    );
    await tester.pumpAndSettle();
  }

  Future<void> tapChip(WidgetTester tester, String label) async {
    final chip = find.widgetWithText(InkWell, label);
    expect(chip, findsOneWidget, reason: 'the $label chip is offered');
    await tester.ensureVisible(chip);
    await tester.tap(chip);
    await tester.pumpAndSettle();
  }

  final sheetTitle = find.byKey(const ValueKey('topic-sheet-title'));
  final questionTap = find.byKey(const ValueKey('question-tap'));
  final questionRegion = find.byKey(const ValueKey('question-region'));
  final pill = find.byKey(const ValueKey('topic-pill'));

  Future<void> dismissSheet(WidgetTester tester) async {
    expect(sheetTitle, findsOneWidget, reason: 'a sheet is open to dismiss');
    Navigator.of(tester.element(sheetTitle)).pop();
    await tester.pumpAndSettle();
  }

  Future<void> openContext(WidgetTester tester) => tapChip(tester, 'Context');

  final topicPage = find.byKey(const ValueKey('topic-page'));

  Future<void> passTopicPage(WidgetTester tester) async {
    expect(topicPage, findsOneWidget, reason: 'a topic page is shown to pass');
    await tester.drag(
      find.descendant(
        of: topicPage,
        matching: find.byKey(const ValueKey('answer-region')),
      ),
      const Offset(0, -20000),
      warnIfMissed: false,
    );
    await tester.pumpAndSettle();
    await tapChip(tester, 'Next');
    expect(topicPage, findsNothing, reason: 'Next left the topic page');
  }

  // Card 1 introduces the topic this sitting behind the topic's page;
  // card 2 is the steady state: the sheet waits for a tap.
  Future<void> advanceToSecondCard(WidgetTester tester) async {
    await passTopicPage(tester);
    await tapChip(tester, 'Reveal');
    await tapChip(tester, 'Seen');
  }

  String withTopic({String heading = _heading}) =>
      '---\ntitle: Roads\n---\n# $heading\n$_prose\n\n## q1?\na1\n\n## q2?\na2\n';

  testWidgets(
    'a card under a topic names it only by a Context chip: no pill, no heading, no prose, no question tap',
    (tester) async {
      await pumpReview(tester, withTopic());
      await advanceToSecondCard(tester);

      expect(pill, findsNothing, reason: 'the title pill is gone');
      expect(
        find.text(_heading),
        findsNothing,
        reason: 'the heading shows only inside the sheet',
      );
      expect(find.text('Context'), findsOneWidget, reason: 'the chip before the reveal');
      expect(
        find.text(_prose),
        findsNothing,
        reason: 'a card after the first shows the topic only on demand',
      );
      expect(questionTap, findsNothing, reason: 'the question is no tap target');
      await tester.tap(questionRegion);
      await tester.pumpAndSettle();
      expect(sheetTitle, findsNothing, reason: 'a tap on the question opens nothing');
    },
  );

  testWidgets('a topic-less card has no tap target and a tap on its question opens nothing', (
    tester,
  ) async {
    await pumpReview(tester, '---\ntitle: Plain\n---\n## q?\na\n');

    expect(questionTap, findsNothing, reason: 'nothing to open');
    expect(pill, findsNothing);
    expect(find.text('Context'), findsNothing);
    await tester.tap(questionRegion);
    await tester.pumpAndSettle();
    expect(sheetTitle, findsNothing, reason: 'no sheet opened');
  });

  testWidgets('the Context chip opens the topic sheet with heading and prose', (
    tester,
  ) async {
    await pumpReview(tester, withTopic());
    await advanceToSecondCard(tester);
    await openContext(tester);

    expect(sheetTitle, findsOneWidget, reason: 'the sheet opened');
    expect((tester.widget(sheetTitle) as Text).data, _heading);
    expect(find.text(_prose), findsOneWidget, reason: 'the prose is in the sheet');
  });

  testWidgets('the open sheet closes from its Close button, and the chip reopens it', (
    tester,
  ) async {
    await pumpReview(tester, withTopic());
    await advanceToSecondCard(tester);
    await openContext(tester);

    final close = find.byKey(const ValueKey('topic-sheet-close'));
    expect(close, findsOneWidget, reason: 'the sheet shows a Close button');
    await tester.tap(close);
    await tester.pumpAndSettle();
    expect(sheetTitle, findsNothing, reason: 'Close dismissed the sheet');
    await openContext(tester);
    expect(sheetTitle, findsOneWidget, reason: 'the chip reopens it afterwards');
  });

  testWidgets(
    'law: every form of the help sheet has no close mark and ends in a full-width Close button that stays at its bottom edge',
    (tester) async {
      addTearDown(tester.view.reset);
      tester.view.physicalSize = const Size(1080, 2280);
      tester.view.devicePixelRatio = 3.0;
      ReviewSentenceModel sentence(String text) => ReviewSentenceModel(
        text: text,
        runs: [
          InlineRunModel(text: text, bold: false, italic: false, code: false),
        ],
      );
      final longProse = List.filled(80, 'Applies on public roads.').join(' ');
      ReviewCardModel card({
        List<String> topic = const [],
        List<String> hints = const [],
      }) => ReviewCardModel(
        front: 'q?',
        frontRuns: const [],
        back: const ['a'],
        backRuns: const [],
        backUnits: const [],
        answerSteps: const [],
        reshaped: false,
        note: const [],
        images: const [],
        imagesBack: const [],
        topic: topic,
        hints: [
          for (final hint in hints) [sentence(hint)],
        ],
      );
      final sheetFinder = find.byType(ReviewHelpSheet);
      final close = find.byKey(const ValueKey('topic-sheet-close'));

      for (final (name, model, mode, scrolls) in [
        ('context only', card(topic: [_heading, _prose]), ReviewHelpMode.topic, false),
        ('hints only', card(hints: ['first clue']), ReviewHelpMode.hint, false),
        (
          'both, on context',
          card(topic: [_heading, _prose], hints: ['first clue']),
          ReviewHelpMode.topic,
          false,
        ),
        (
          'both, on hints',
          card(topic: [_heading, _prose], hints: ['first clue']),
          ReviewHelpMode.hint,
          false,
        ),
        ('long context', card(topic: [_heading, longProse]), ReviewHelpMode.topic, true),
        ('long hint', card(hints: [longProse]), ReviewHelpMode.hint, true),
      ]) {
        final navigator = GlobalKey<NavigatorState>();
        await tester.pumpWidget(
          MaterialApp(
            key: ValueKey(name),
            navigatorKey: navigator,
            theme: alixDark(),
            home: const SizedBox.shrink(),
          ),
        );
        navigator.currentState!.push(
          MaterialPageRoute<void>(
            builder: (_) => Scaffold(
              body: Align(
                alignment: Alignment.bottomCenter,
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxHeight: 320),
                  child: ReviewHelpSheet(
                    card: model,
                    mode: mode,
                    openedHints: () => 1,
                    onNextHint: () {},
                  ),
                ),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();

        expect(
          find.descendant(of: sheetFinder, matching: find.byType(ReviewChip)),
          findsNothing,
          reason: '$name: the sheet holds no chip to another sheet',
        );
        if (name.startsWith('both')) {
          final topicMode = mode == ReviewHelpMode.topic;
          expect(
            find.text('first clue'),
            topicMode ? findsNothing : findsOneWidget,
            reason: '$name: hint text belongs to the hint sheet alone',
          );
          expect(
            find.text(_prose),
            topicMode ? findsOneWidget : findsNothing,
            reason: '$name: topic prose belongs to the context sheet alone',
          );
        }
        expect(
          find.descendant(of: sheetFinder, matching: find.byIcon(Icons.close)),
          findsNothing,
          reason: '$name: no close mark',
        );
        expect(
          find.descendant(of: close, matching: find.text('Close')),
          findsOneWidget,
          reason: '$name: the button is labelled',
        );
        final sheet = tester.getRect(sheetFinder);
        final button = tester.getRect(close);
        expect(
          sheet.bottom - button.bottom,
          inInclusiveRange(0, 24),
          reason: '$name: Close sits at the bottom edge: sheet $sheet, button $button',
        );
        expect(
          button.width,
          greaterThanOrEqualTo(sheet.width - 40),
          reason: '$name: Close spans the sheet: sheet $sheet, button $button',
        );
        expect(
          button.height,
          greaterThanOrEqualTo(48),
          reason: '$name: a thumb-sized target: button $button',
        );
        final position = tester
            .state<ScrollableState>(
              find.descendant(of: sheetFinder, matching: find.byType(Scrollable)),
            )
            .position;
        expect(
          position.maxScrollExtent > 0,
          scrolls,
          reason: '$name: fixture, the content scrolls: ${position.maxScrollExtent}',
        );
        position.jumpTo(position.maxScrollExtent);
        await tester.pump();
        expect(
          tester.getRect(close),
          button,
          reason: '$name: Close stays in place when the content is scrolled to its end',
        );
        await tester.tap(close);
        await tester.pumpAndSettle();
        expect(sheetFinder, findsNothing, reason: '$name: a tap on Close pops the sheet');
      }
    },
  );

  testWidgets('a topic too long for the screen keeps the sheet below the status bar and its Close button on screen', (
    tester,
  ) async {
    addTearDown(tester.view.reset);
    tester.view.physicalSize = const Size(1080, 2280);
    tester.view.devicePixelRatio = 3.0;
    tester.view.padding = const FakeViewPadding(top: 24 * 3);
    final longProse = List.filled(60, 'Applies on public roads and private ones.').join('\n\n');
    await pumpReview(
      tester,
      '---\ntitle: Roads\n---\n# $_heading\n$longProse\n\n## q1?\na1\n\n## q2?\na2\n',
    );
    await advanceToSecondCard(tester);
    await openContext(tester);

    final toolbarTop = tester.getRect(find.byType(AppBar)).bottom - kToolbarHeight;
    final sheet = tester.getRect(find.byType(TopicSheet));
    final mark = tester.getRect(find.byKey(const ValueKey('topic-sheet-close')));
    expect(
      sheet.top,
      greaterThanOrEqualTo(toolbarTop),
      reason: 'the sheet stops at the session header\'s top edge: sheet=$sheet header top=$toolbarTop',
    );
    expect(
      mark.bottom,
      lessThanOrEqualTo(sheet.bottom),
      reason: 'the Close button is inside the sheet: button=$mark sheet=$sheet',
    );
    expect(
      mark.top,
      greaterThan(sheet.center.dy),
      reason: 'the Close button is in the lower half: button=$mark sheet=$sheet',
    );
  });

  testWidgets(
    'the first introduction from a topic shows its page once and opens no sheet; the Context glyph opens the sheet before and after the reveal, and the second card comes without the page',
    (tester) async {
      await pumpReview(tester, withTopic());

      expect(
        topicPage,
        findsOneWidget,
        reason: "card 1 is the sitting's first introduction from the topic",
      );
      expect(find.text(_heading), findsOneWidget, reason: 'the heading is on the page');
      expect(find.text(_prose), findsOneWidget, reason: 'the prose is on the page');
      expect(sheetTitle, findsNothing, reason: 'no sheet opens by itself');
      expect(find.text('Reveal'), findsNothing, reason: 'the card waits behind the page');

      await passTopicPage(tester);
      expect(find.text(_prose), findsNothing, reason: 'the prose is never on the card face');
      await openContext(tester);
      expect(sheetTitle, findsOneWidget, reason: 'the chip is the reopen route');
      await dismissSheet(tester);

      await tapChip(tester, 'Reveal');
      expect(
        [topicPage.evaluate().length, sheetTitle.evaluate().length],
        [0, 0],
        reason: 'a state rebuild on the same card brings back neither page nor sheet',
      );
      await openContext(tester);
      expect(sheetTitle, findsOneWidget, reason: 'Context stays in the bar after the reveal');
      await dismissSheet(tester);

      await tapChip(tester, 'Seen');
      expect(
        [topicPage.evaluate().length, sheetTitle.evaluate().length],
        [0, 0],
        reason: 'card 2 from the same topic comes without page or sheet',
      );
      await openContext(tester);
      expect(sheetTitle, findsOneWidget, reason: 'card 2 opens its topic from the chip');
    },
  );

  testWidgets(
    'distinct topics with the same heading and front each show their page once',
    (tester) async {
      await pumpReview(
        tester,
        '---\ntitle: Repeated\n---\n'
        '# Shared\nFirst topic.\n\n## same?\na1\n\n'
        '# Shared\nSecond topic.\n\n## same?\na2\n',
      );

      expect(find.text('First topic.'), findsOneWidget, reason: 'the first topic\'s page');
      await passTopicPage(tester);
      await tapChip(tester, 'Reveal');
      await tapChip(tester, 'Seen');

      expect(
        [topicPage.evaluate().length, find.text('Second topic.').evaluate().length],
        [1, 1],
        reason:
            'the next card belongs to a different topic, so its first introduction shows that topic\'s page even when heading and front text repeat',
      );
    },
  );

  testWidgets(
    'topic prose joins hard-wrapped lines into one paragraph and breaks at a blank line',
    (tester) async {
      final card = ReviewCardModel(
        front: 'q?',
        frontRuns: const [],
        back: const ['a'],
        backRuns: const [],
        backUnits: const [],
        answerSteps: const [],
        reshaped: false,
        note: const [],
        images: const [],
        imagesBack: const [],
        topic: const [_heading, 'Line one', 'line two.', '', 'Line three.'],
      );
      await tester.pumpWidget(
        MaterialApp(
          theme: alixDark(),
          home: TopicSheet(card: card),
        ),
      );

      expect(
        find.text('Line one line two.'),
        findsOneWidget,
        reason: 'a hard wrap is a space inside one paragraph',
      );
      expect(
        find.text('Line three.'),
        findsOneWidget,
        reason: 'a blank line starts a new paragraph',
      );
    },
  );

  testWidgets('a fence-shaped topic heading never opens a prose code block', (
    tester,
  ) async {
    await pumpReview(tester, withTopic(heading: '```text'));

    final prose = tester.widget<Text>(find.text(_prose));
    expect(
      prose.style?.fontFamily,
      isNot('IBM Plex Mono'),
      reason:
          'heading/prose boundary: expected ordinary topic prose, actual font family ${prose.style?.fontFamily}',
    );
  });
}

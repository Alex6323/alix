import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/picker/picker_widgets.dart';
import 'package:alix_mobile/review/review_bottom_bar.dart';
import 'package:alix_mobile/review/review_card.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/sketch.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/theme.dart';

import 'review_cloze_reveal_test.dart' show openCard;

String _deck({required bool topic, required bool hint, bool note = false}) =>
    '${topic ? '# Ownership\nWho frees a value, and when.\n\n' : ''}'
    '## What does `Rc<T>` count?\n'
    '${hint ? '> [!TIP]\n> Think about sharing.\n\n---\n' : ''}'
    'The number of owners of the shared value.\n'
    '${note ? '> [!NOTE]\n> A count, not a lock.\n' : ''}'
    '<!-- id: card-slots -->\n';

final _gradeBar = find.byKey(const ValueKey('grade-bar'));

/// The bar as drawn: each slot's label, with a trailing `-` when dimmed, or
/// the grades while they hold the bar.
List<String> _bar(WidgetTester tester) => _gradeBar.evaluate().isNotEmpty
    ? [
        for (final chip in tester.widgetList<ReviewChip>(
          find.descendant(of: _gradeBar, matching: find.byType(ReviewChip)),
        ))
          chip.label,
      ]
    : [
        for (final item
            in tester.widget<PickerBottomBar>(find.byType(PickerBottomBar)).items)
          '${item.label}${item.onPressed == null ? '-' : ''}',
      ];

Future<void> _pump(
  WidgetTester tester,
  ReviewCardModel card, {
  bool revealed = false,
  bool tutor = false,
  bool live = false,
  bool introducing = false,
  bool keyboardOpen = false,
  ReviewBarOffers? sitting,
  VoidCallback? onSkip,
  ValueChanged<ReviewBarItem>? onBar,
  double textScale = 1,
}) async {
  final attempt = TextEditingController();
  addTearDown(attempt.dispose);
  await tester.pumpWidget(
    MaterialApp(
      debugShowCheckedModeBanner: false,
      theme: alixDark(),
      builder: (context, child) => MediaQuery(
        data: MediaQuery.of(context).copyWith(textScaler: TextScaler.linear(textScale)),
        child: child!,
      ),
      home: Scaffold(
        body: ReviewCardView(
          state: ReviewStateModel(
            card: card, mode: ReviewMode.flip, depth: ReviewDepth.recall,
            input: ReviewInput.type, introducing: introducing, choices: null,
            finished: false, remaining: 1, reviews: 0, passed: 0, failed: 0,
            introduced: 0, partial: 0, canRestart: false, dueLeft: 1, newLeft: 0,
          ),
          revealed: revealed, revealedLines: 0, choice: null, multiChoice: null,
          multiSelected: const {}, checkFeedback: null, typelineChecked: const [],
          tickedKeypoints: const {}, sketch: Sketch(),
          onSketchBegin: (_, _) {}, onSketchExtend: (_) {}, onSketchEnd: () {},
          onSketchTool: (_) {}, onSketchUndo: () {}, onSketchClear: () {},
          attemptOpen: false, attemptController: attempt, typedControllers: const [],
          serverLive: tutor || live,
          tutorCard: tutor
              ? ReviewTutorCardModel(
                  id: 'card-slots', deckId: 'deck-d', subject: 's', front: 'f',
                  back: const ['b'], line: 1)
              : null,
          verdictGrade: ReviewGrade.pass,
          onChoose: (_) {}, onToggleChoice: (_) {}, onSubmitChoices: () {},
          onCheck: (_) {}, onOpenAttempt: () {}, onToggleKeypoint: (_) {},
          onReveal: () {}, onRevealNextLine: () {}, onIntroduce: () {},
          onGrade: (_) {},
          onOpenTutor: (_) => onBar?.call(ReviewBarItem.ask),
          onOpenTopic: (_) => onBar?.call(ReviewBarItem.context),
          onOpenHint: (_) => onBar?.call(ReviewBarItem.hint),
          onSkip: onSkip,
          onOpenSource: (_) => onBar?.call(ReviewBarItem.source),
          onHide: (_) => onBar?.call(ReviewBarItem.hide),
          onOpenNotes: (_) => onBar?.call(ReviewBarItem.notes),
          barOffers: sitting,
          keyboardOpen: keyboardOpen,
        ),
      ),
    ),
  );
  await tester.pump();
}

Future<void> _loadFonts() async {
  Future<ByteData> bytes(String path) async =>
      (await File(path).readAsBytes()).buffer.asByteData();
  final sans = FontLoader('IBM Plex Sans');
  for (final weight in const ['400', '500', '600', '700']) {
    sans.addFont(bytes('assets/fonts/ibm-plex-sans-$weight.ttf'));
  }
  final mono = FontLoader('IBM Plex Mono');
  for (final weight in const ['400', '600']) {
    mono.addFont(bytes('assets/fonts/ibm-plex-mono-$weight.ttf'));
  }
  await sans.load();
  await mono.load();
}

void main() {
  setUpAll(() async {
    await RustLib.init();
    await _loadFonts();
  });

  test('law: the slots follow the state in order, dimmed where this card cannot offer one', () {
    ReviewBarOffers sitting({bool c = false, bool h = false, bool s = false, bool n = false}) =>
        ReviewBarOffers(context: c, hints: h, source: s, notes: n);
    List<String> slots({
      required bool answered,
      required ReviewBarOffers sitting,
      bool context = false,
      bool hint = false,
      bool skip = true,
      bool source = false,
      bool live = false,
      bool ask = false,
      bool notes = false,
    }) => [
      for (final slot in reviewBarSlots(
        answered: answered, sitting: sitting, hasContext: context, hasHint: hint,
        canSkip: skip, hasSource: source, askLive: live, canAsk: ask, hasNotes: notes,
      ))
        '${slot.item.name}${slot.enabled ? '' : '-'}',
    ];
    final all = sitting(c: true, h: true, s: true, n: true);
    final rows = <(String, List<String>, List<String>)>[
      ('a bare sitting before the answer', slots(answered: false, sitting: sitting()), ['skip']),
      ('a bare sitting after the answer', slots(answered: true, sitting: sitting()), ['hide']),
      (
        'everything offered before the answer',
        slots(answered: false, sitting: all, context: true, hint: true),
        ['context', 'hint', 'skip'],
      ),
      (
        'everything offered after the answer',
        slots(answered: true, sitting: all, context: true, source: true, live: true, ask: true, notes: true),
        ['context', 'source', 'hide', 'ask', 'notes'],
      ),
      (
        'the sitting offers what this card lacks, before',
        slots(answered: false, sitting: all),
        ['context-', 'hint-', 'skip'],
      ),
      (
        'the sitting offers what this card lacks, after',
        slots(answered: true, sitting: all, live: true),
        ['context-', 'source-', 'hide', 'ask-', 'notes-'],
      ),
      ('no live server leaves Ask out', slots(answered: true, sitting: sitting(), ask: true), ['hide']),
      ('nowhere to skip to dims Skip', slots(answered: false, sitting: sitting(), skip: false), ['skip-']),
    ];
    for (final (label, actual, expected) in rows) {
      expect(actual, expected, reason: label);
    }
  });

  testWidgets('law: the card draws the bar of its state under the centred action row', (tester) async {
    tester.view.physicalSize = const Size(1080, 2280);
    tester.view.devicePixelRatio = 3.0;
    addTearDown(tester.view.reset);
    final size = tester.view.physicalSize / tester.view.devicePixelRatio;
    final plain = openCard(_deck(topic: false, hint: false));
    final full = openCard(_deck(topic: true, hint: true, note: true));
    final everything = ReviewBarOffers(context: true, hints: true, source: true, notes: true);

    Future<void> row(String label, List<String> expected, Future<void> Function() pump) async {
      await pump();
      expect(_bar(tester), expected, reason: label);
      final bar = tester.getRect(
        _gradeBar.evaluate().isNotEmpty ? _gradeBar : find.byType(PickerBottomBar),
      );
      expect(bar.bottom, size.height, reason: '$label: the bar sits on the bottom edge');
      expect(bar.height, PickerBottomBar.height, reason: '$label: the bar keeps its height');
      for (final text in ['Reveal', 'Seen', 'Next']) {
        final chip = find.text(text);
        if (chip.evaluate().isEmpty) continue;
        expect(tester.getRect(chip).bottom, lessThan(bar.top), reason: '$label: $text is above the bar');
      }
    }

    await row('a card with context and a hint', ['Context', 'Hint', 'Skip'],
        () => _pump(tester, full, onSkip: () {}));
    final reveal = tester.getCenter(find.text('Reveal'));
    expect((reveal.dx - size.width / 2).abs(), lessThanOrEqualTo(1), reason: 'Reveal sits on the centre');
    await row('a bare card', ['Skip'], () => _pump(tester, plain, onSkip: () {}));
    await row('a bare card in a sitting that offers everything', ['Context-', 'Hint-', 'Skip'],
        () => _pump(tester, plain, sitting: everything, onSkip: () {}));
    await row('no skip handler', ['Skip-'], () => _pump(tester, plain));
    await row('an introducing card before the reveal', ['Context', 'Hint-', 'Skip'],
        () => _pump(tester, full, introducing: true, onSkip: () {}));
    await row('an introducing card after the reveal', ['Context', 'Hide', 'Notes'],
        () => _pump(tester, full, introducing: true, revealed: true));
    Future<void> Function() graded(Future<void> Function() pump) => () async {
      await tester.pumpWidget(const SizedBox());
      await pump();
      await tester.tap(find.text('Partly'));
      await tester.pump();
    };
    await row('answered, no grade picked yet', ['Missed it', 'Partly', 'Got it'],
        () => _pump(tester, full, revealed: true, tutor: true));
    await row('graded, no server', ['Context', 'Hide', 'Notes'],
        graded(() => _pump(tester, full, revealed: true)));
    await row('graded, with a tutor', ['Context', 'Hide', 'Ask', 'Notes'],
        graded(() => _pump(tester, full, revealed: true, tutor: true)));
    await row('graded, a live server and no tutor card', ['Context', 'Hide', 'Ask-', 'Notes'],
        graded(() => _pump(tester, full, revealed: true, live: true)));
    await row('graded bare card in a sitting that offers everything',
        ['Context-', 'Source-', 'Hide', 'Notes-'],
        graded(() => _pump(tester, plain, revealed: true, sitting: everything)));
  });

  testWidgets('each bar glyph calls its own handler', (tester) async {
    tester.view.physicalSize = const Size(1080, 2280);
    tester.view.devicePixelRatio = 3.0;
    addTearDown(tester.view.reset);
    final full = openCard(_deck(topic: true, hint: true, note: true));
    final tapped = <ReviewBarItem>[];
    await _pump(tester, full, onSkip: () => tapped.add(ReviewBarItem.skip), onBar: tapped.add);
    for (final key in ['bar-context', 'bar-hint', 'bar-skip']) {
      await tester.tap(find.byKey(ValueKey(key)));
    }
    await _pump(tester, full, revealed: true, tutor: true, onBar: tapped.add);
    await tester.tap(find.text('Partly'));
    await tester.pump();
    for (final key in ['bar-context', 'bar-hide', 'ask-glyph', 'bar-notes']) {
      await tester.tap(find.byKey(ValueKey(key)));
    }
    expect(tapped, [
      ReviewBarItem.context,
      ReviewBarItem.hint,
      ReviewBarItem.skip,
      ReviewBarItem.context,
      ReviewBarItem.hide,
      ReviewBarItem.ask,
      ReviewBarItem.notes,
    ]);
  });

  testWidgets('the bar is absent while the keyboard is open and back when it closes', (tester) async {
    final card = openCard(_deck(topic: true, hint: true));
    await _pump(tester, card, keyboardOpen: true);
    expect(find.byType(PickerBottomBar), findsNothing, reason: 'keyboard open');
    expect(find.text('Reveal'), findsOneWidget, reason: 'the action row stays');
    await _pump(tester, card);
    expect(find.byType(PickerBottomBar), findsOneWidget, reason: 'keyboard closed');
  });

  testWidgets('after answering, equal grade buttons fill the bar at any text size', (tester) async {
    tester.view.physicalSize = const Size(1080, 2280);
    tester.view.devicePixelRatio = 3.0;
    addTearDown(tester.view.reset);
    final width = tester.view.physicalSize.width / tester.view.devicePixelRatio;
    for (final scale in [1.0, 2.0]) {
      final label = 'text x$scale';
      await _pump(tester, openCard(_deck(topic: true, hint: true)), revealed: true, tutor: true, textScale: scale);
      final rects = [
        for (final grade in ['Missed it', 'Partly', 'Got it'])
          tester.getRect(find.ancestor(of: find.text(grade), matching: find.byType(ReviewChip))),
      ];
      for (final rect in rects.skip(1)) {
        expect((rect.width - rects.first.width).abs(), lessThanOrEqualTo(0.5),
            reason: '$label: grade buttons are equal width (${rects.map((r) => r.width)})');
      }
      final group = (rects.first.left + rects.last.right) / 2;
      expect((group - width / 2).abs(), lessThanOrEqualTo(1),
          reason: '$label: the grade group centre $group sits on the screen centre');
      for (final rect in rects) {
        expect(rect.left >= 0 && rect.right <= width, isTrue,
            reason: '$label: grade button $rect stays on screen');
      }
      final bar = tester.getRect(_gradeBar);
      for (final (index, grade) in ['Missed it', 'Partly', 'Got it'].indexed) {
        final rect = rects[index];
        expect(rect.top >= bar.top && rect.bottom <= bar.bottom, isTrue,
            reason: '$label: grade button $rect is inside the bar $bar');
        final text = tester.getRect(find.text(grade));
        expect(text.left >= rect.left && text.right <= rect.right, isTrue,
            reason: '$label: the label $text stays inside its button $rect');
      }
      expect(find.byType(ReviewBottomBar), findsNothing, reason: '$label: no tools beside the grades');
      expect(tester.takeException(), isNull, reason: '$label: no layout error');
    }
  });
}

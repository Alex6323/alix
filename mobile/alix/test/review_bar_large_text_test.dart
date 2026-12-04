import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/review_card.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/sketch.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/theme.dart';

import 'review_cloze_reveal_test.dart' show openCard;

String _deck({required bool topic, required bool hint}) =>
    '${topic ? '# Ownership\nWho frees a value, and when.\n\n' : ''}'
    '## What does `Rc<T>` count?\n'
    '${hint ? '> [!TIP]\n> Think about sharing.\n\n---\n' : ''}'
    'The number of owners of the shared value.\n'
    '<!-- id: card-slots -->\n';

Future<void> _pump(
  WidgetTester tester,
  ReviewCardModel card, {
  bool revealed = false,
  bool tutor = false,
  TextScaler? textScaler,
}) async {
  final attempt = TextEditingController();
  addTearDown(attempt.dispose);
  await tester.pumpWidget(
    MaterialApp(
      debugShowCheckedModeBanner: false,
      theme: alixDark(),
      builder: textScaler == null
          ? null
          : (context, child) => MediaQuery(
              data: MediaQuery.of(context).copyWith(textScaler: textScaler),
              child: child!,
            ),
      home: Scaffold(
        body: ReviewCardView(
          state: ReviewStateModel(
            card: card,
            mode: ReviewMode.flip,
            depth: ReviewDepth.recall,
            input: ReviewInput.type,
            introducing: false,
            choices: null,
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
          ),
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
          attemptOpen: false,
          attemptController: attempt,
          typedControllers: const [],
          serverLive: tutor,
          tutorCard: tutor
              ? ReviewTutorCardModel(
                  id: 'card-slots',
                  deckId: 'deck-d',
                  subject: 's',
                  front: 'f',
                  back: const ['b'],
                  line: 1,
                )
              : null,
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
          onOpenHint: (_) {},
        ),
      ),
    ),
  );
  await tester.pump();
}

void main() {
  setUpAll(() async => RustLib.init());

  testWidgets(
    'large text keeps the bar glyphs separate, on screen and at least 44 high, under the action',
    (tester) async {
      tester.view.physicalSize = const Size(1080, 2280);
      tester.view.devicePixelRatio = 3.0;
      addTearDown(tester.view.reset);
      await _pump(
        tester,
        openCard(_deck(topic: true, hint: true)),
        textScaler: const TextScaler.linear(2),
      );

      final slots = [
        for (final key in ['bar-context', 'bar-hint', 'bar-skip'])
          tester.getRect(find.byKey(ValueKey(key))),
      ];
      final reveal = tester.getRect(
        find.ancestor(of: find.text('Reveal'), matching: find.byType(ReviewChip)),
      );
      for (final (index, slot) in slots.indexed) {
        expect(slot.height, greaterThanOrEqualTo(44), reason: 'slot $index $slot');
        expect(slot.left >= 0 && slot.right <= 360, isTrue, reason: 'slot $index $slot is on screen');
        expect(slot.top, greaterThanOrEqualTo(reveal.bottom), reason: 'slot $index $slot is under Reveal $reveal');
        if (index > 0) {
          expect(slot.left, greaterThanOrEqualTo(slots[index - 1].right), reason: 'slot $index follows slot ${index - 1}');
        }
      }
      for (final label in ['Context', 'Hint', 'Skip']) {
        final text = tester.getRect(find.text(label));
        final slot = slots[['Context', 'Hint', 'Skip'].indexOf(label)];
        expect(text.left >= slot.left && text.right <= slot.right, isTrue,
            reason: 'label $label $text stays inside its slot $slot');
      }
    },
  );
}

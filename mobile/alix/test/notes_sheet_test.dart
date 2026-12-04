import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/notes_sheet.dart';
import 'package:alix_mobile/review/review_card.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/shared/inline_models.dart';
import 'package:alix_mobile/theme.dart';

ReviewNoteModel _note(ReviewBadge badge, String text) => ReviewNoteModel(
  badge: badge,
  units: [
    ReviewSentenceModel(
      text: text,
      runs: [InlineRunModel(text: text, bold: false, italic: false, code: false)],
    ),
  ],
);

// Three notes taller than the list, then two short ones that can never
// reach its top.
final _five = [
  for (final (index, badge) in ReviewBadge.values.indexed)
    _note(badge, List.filled(index < 3 ? 40 : 2, badge.name).join(' ')),
];

Future<void> _pump(
  WidgetTester tester,
  List<ReviewNoteModel> notes, {
  double height = 320,
}) async {
  tester.view.physicalSize = const Size(1080, 2280);
  tester.view.devicePixelRatio = 3.0;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    MaterialApp(
      theme: alixDark(),
      home: Scaffold(
        body: Align(
          alignment: Alignment.bottomCenter,
          child: SizedBox(height: height, child: NotesSheet(notes: notes)),
        ),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

Finder _tab(int index) => find.byKey(ValueKey('notes-tab-$index'));
final _list = find.byKey(const ValueKey('notes-sheet-list'));

Color _underline(WidgetTester tester, int index) {
  final box = tester.widget<Container>(
    find.descendant(of: _tab(index), matching: find.byType(Container)),
  );
  return ((box.decoration! as BoxDecoration).border! as Border).bottom.color;
}

List<int> _underlined(WidgetTester tester, int count) => [
  for (var index = 0; index < count; index++)
    if (_underline(tester, index) != Colors.transparent) index,
];

ScrollPosition _position(WidgetTester tester) => tester
    .state<ScrollableState>(
      find.descendant(of: _list, matching: find.byType(Scrollable)),
    )
    .position;

/// The rule, read off the screen: the last note whose top edge has reached
/// the top of the list.
int _topmostReached(WidgetTester tester) {
  final top = tester.getRect(_list).top;
  final blocks = tester.widgetList(find.byType(NoteBlock)).length;
  var reached = 0;
  for (var index = 0; index < blocks; index++) {
    if (tester.getRect(find.byType(NoteBlock).at(index)).top <= top + 0.5) {
      reached = index;
    }
  }
  return reached;
}

void main() {
  testWidgets('one tab per note, each with its badge glyph and colour', (
    tester,
  ) async {
    await _pump(tester, _five);
    expect(find.text('Notes'), findsOneWidget);
    for (final (index, badge) in ReviewBadge.values.indexed) {
      final icon = tester.widget<Icon>(
        find.descendant(of: _tab(index), matching: find.byType(Icon)),
      );
      final colour = badgeColour(badge, Brightness.dark);
      expect(icon.icon, noteBadgeGlyph(badge), reason: '${badge.name}: glyph');
      expect(
        icon.color,
        index == 0 ? colour : colour.withValues(alpha: 0.6),
        reason: '${badge.name}: the badge colour, dimmed unless underlined',
      );
    }
    expect(
      {for (final badge in ReviewBadge.values) noteBadgeGlyph(badge)}.length,
      ReviewBadge.values.length,
      reason: 'every badge has its own glyph',
    );
    expect(_tab(5), findsNothing, reason: 'no sixth tab');
    expect(
      _underline(tester, 0),
      badgeColour(ReviewBadge.note, Brightness.dark),
      reason: 'the underline is in the badge colour',
    );
  });

  testWidgets('a card with one note shows no tabs', (tester) async {
    await _pump(tester, [_note(ReviewBadge.tip, 'One note.')]);
    expect(find.byKey(const ValueKey('notes-sheet-tabs')), findsNothing);
    expect(find.text('One note.'), findsOneWidget);
  });

  testWidgets(
    'law: the underline follows the list: first at rest, the note that reached the top after a scroll, the last one at the end',
    (tester) async {
      await _pump(tester, _five);
      expect(_underlined(tester, 5), [0], reason: 'at rest');
      final position = _position(tester);
      expect(position.maxScrollExtent, greaterThan(0), reason: 'fixture: the list scrolls');

      final listTop = tester.getRect(_list).top;
      for (final index in [1, 2]) {
        final top = tester.getRect(find.byType(NoteBlock).at(index)).top;
        position.jumpTo(position.pixels + top - listTop);
        await tester.pump();
        expect(_topmostReached(tester), index, reason: 'fixture: note $index is at the top');
        expect(_underlined(tester, 5), [index], reason: 'note $index reached the top');
      }

      position.jumpTo(position.pixels - 4);
      await tester.pump();
      expect(_underlined(tester, 5), [1], reason: 'just short of note 2: still note 1');

      position.jumpTo(position.maxScrollExtent);
      await tester.pump();
      expect(_topmostReached(tester), lessThan(4), reason: 'fixture: the last note cannot reach the top');
      expect(_underlined(tester, 5), [4], reason: 'the end of the list underlines the last note');
    },
  );

  testWidgets(
    'a tap jumps to the note and underlines it until the next drag returns the underline to the rule',
    (tester) async {
      await _pump(tester, _five);
      final position = _position(tester);

      await tester.tap(_tab(2));
      await tester.pump();
      expect(_underlined(tester, 5), [2], reason: 'the tapped tab');
      expect(
        (tester.getRect(find.byType(NoteBlock).at(2)).top - tester.getRect(_list).top).abs(),
        lessThanOrEqualTo(0.5),
        reason: 'the tapped note sits at the top of the list',
      );

      await tester.tap(_tab(3));
      await tester.pump();
      expect(position.pixels, position.maxScrollExtent, reason: 'fixture: note 3 goes as far as the list does');
      expect(_underlined(tester, 5), [3], reason: 'the tapped tab, though the list is at its end');

      await tester.drag(_list, const Offset(0, 60));
      await tester.pumpAndSettle();
      expect(position.pixels, lessThan(position.maxScrollExtent), reason: 'fixture: the drag left the end');
      expect(
        _underlined(tester, 5),
        [_topmostReached(tester)],
        reason: 'after a drag the rule decides again',
      );
    },
  );

  testWidgets('notes that fit underline the first tab, and a tap still marks its tab', (
    tester,
  ) async {
    await _pump(
      tester,
      [_note(ReviewBadge.note, 'Short one.'), _note(ReviewBadge.warning, 'Short two.')],
      height: 600,
    );
    expect(_position(tester).maxScrollExtent, 0, reason: 'fixture: nothing to scroll');
    expect(_underlined(tester, 2), [0]);
    await tester.tap(_tab(1));
    await tester.pump();
    expect(_underlined(tester, 2), [1]);
  });
}

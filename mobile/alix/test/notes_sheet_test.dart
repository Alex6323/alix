import 'dart:ui' show Tristate;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/review/notes_sheet.dart';
import 'package:alix_mobile/review/review_card.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/shared/inline_models.dart';
import 'package:alix_mobile/theme.dart';

import 'support/app_fonts.dart';
import 'support/review_card_host.dart' show renderShot;

const _titles = ['Note', 'Tip', 'Important', 'Warning', 'Caution'];

ReviewNoteModel _note(ReviewBadge badge, String text) => ReviewNoteModel(
  badge: badge,
  units: [
    ReviewSentenceModel(
      text: text,
      runs: [InlineRunModel(text: text, bold: false, italic: false, code: false)],
    ),
  ],
);

String _body(ReviewBadge badge) => 'About ${badge.name}.';

final _five = [for (final badge in ReviewBadge.values) _note(badge, _body(badge))];

final _longBody = List.filled(120, 'long').join(' ');

Future<void> _pump(WidgetTester tester, List<ReviewNoteModel> notes) async {
  tester.view.physicalSize = const Size(1080, 2280);
  tester.view.devicePixelRatio = 3.0;
  addTearDown(tester.view.reset);
  final navigator = GlobalKey<NavigatorState>();
  await tester.pumpWidget(
    RepaintBoundary(
      key: const ValueKey('shot'),
      child: MaterialApp(
        key: UniqueKey(),
        debugShowCheckedModeBanner: false,
        navigatorKey: navigator,
        theme: alixDark(),
        home: const SizedBox.shrink(),
      ),
    ),
  );
  navigator.currentState!.push(
    MaterialPageRoute<void>(
      builder: (_) => Scaffold(
        body: Align(
          alignment: Alignment.bottomCenter,
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxHeight: 320),
            child: NotesSheet(notes: notes),
          ),
        ),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

Finder _tab(int index) => find.byKey(ValueKey('notes-tab-$index'));
final _sheet = find.byType(NotesSheet);
final _list = find.byKey(const ValueKey('notes-sheet-list'));
final _tabs = find.byKey(const ValueKey('notes-sheet-tabs'));
final _close = find.byKey(const ValueKey('notes-sheet-close'));
final _title = find.byKey(const ValueKey('notes-sheet-title'));

void _expectTitle(WidgetTester tester, ReviewBadge badge, String step) {
  final kind = _titles[badge.index];
  final title = tester.widget<Text>(_title);
  final medium = Theme.of(tester.element(_title)).textTheme.titleMedium!;
  expect(
    [title.data, title.style?.color, title.style?.fontSize, title.style?.fontWeight],
    [kind, badgeColour(badge, Brightness.dark), medium.fontSize, medium.fontWeight],
    reason: '$step: the title is the kind, in its colour, at the title size',
  );
  expect(
    tester.getSemantics(_title).label,
    'Notes: $kind',
    reason: '$step: the sheet is announced as notes',
  );
  expect(
    [
      for (final word in ['Notes', badge.name.toUpperCase()])
        find.descendant(of: _sheet, matching: find.text(word)).evaluate().length,
    ],
    [0, 0],
    reason: '$step: no "Notes" title and no badge word',
  );
}

void _expectFlush(WidgetTester tester, String body, String step) {
  final title = tester.getRect(_title);
  final text = tester.getRect(find.text(body, findRichText: true));
  expect(
    text.left,
    title.left,
    reason: '$step: the note $text starts at the left edge of the title $title',
  );
  final bars = find
      .descendant(of: _list, matching: find.byType(Container))
      .evaluate()
      .map((element) => (element.widget as Container).decoration)
      .whereType<BoxDecoration>()
      .where((decoration) => decoration.border != null);
  expect(bars, isEmpty, reason: '$step: no bar at the note');
}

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

List<int> _selected(WidgetTester tester, int count) => [
  for (var index = 0; index < count; index++)
    if (tester.getSemantics(_tab(index)).flagsCollection.isSelected ==
        Tristate.isTrue)
      index,
];

ScrollPosition _position(WidgetTester tester) => tester
    .state<ScrollableState>(
      find.descendant(of: _list, matching: find.byType(Scrollable)),
    )
    .position;

void _expectCloseAtTheBottom(WidgetTester tester, String step) {
  final sheet = tester.getRect(_sheet);
  final close = tester.getRect(_close);
  expect(
    find.descendant(of: _sheet, matching: find.byIcon(Icons.close)),
    findsNothing,
    reason: '$step: no close mark',
  );
  expect(
    find.descendant(of: _close, matching: find.text('Close')),
    findsOneWidget,
    reason: '$step: the button is labelled',
  );
  expect(
    sheet.bottom - close.bottom,
    inInclusiveRange(0, 24),
    reason: '$step: Close sits at the bottom edge: sheet $sheet, button $close',
  );
  expect(
    close.width,
    greaterThanOrEqualTo(sheet.width - 40),
    reason: '$step: Close spans the sheet: sheet $sheet, button $close',
  );
  expect(
    close.height,
    greaterThanOrEqualTo(48),
    reason: '$step: a thumb-sized target: button $close',
  );
}

void main() {
  setUpAll(loadAppFonts);

  testWidgets('one tab per note, each with its badge glyph and colour', (
    tester,
  ) async {
    await _pump(tester, _five);
    final handle = tester.ensureSemantics();
    _expectTitle(tester, ReviewBadge.note, 'opened');
    handle.dispose();
    for (final (index, badge) in ReviewBadge.values.indexed) {
      final icon = tester.widget<Icon>(
        find.descendant(of: _tab(index), matching: find.byType(Icon)),
      );
      final colour = badgeColour(badge, Brightness.dark);
      expect(icon.icon, noteBadgeGlyph(badge), reason: '${badge.name}: glyph');
      expect(icon.size, 20, reason: '${badge.name}: glyph size');
      expect(
        tester.getSize(_tab(index)),
        const Size(48, 40),
        reason: '${badge.name}: a 44 wide tab and its 4 gap, 40 high',
      );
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

  testWidgets(
    'law: the sheet shows the one note of the underlined tab, the first when it opens, above the tabs and Close',
    (tester) async {
      final handle = tester.ensureSemantics();
      await _pump(tester, _five);

      for (final (step, shown) in [
        ('opened', 0),
        ('tab 2', 2),
        ('tab 4', 4),
        ('tab 2 again', 2),
        ('tab 0', 0),
      ]) {
        if (step != 'opened') {
          await tester.tap(_tab(shown));
          await tester.pump();
        }
        for (final (index, badge) in ReviewBadge.values.indexed) {
          expect(
            find.text(_body(badge)),
            index == shown ? findsOneWidget : findsNothing,
            reason: '$step: note $index is ${index == shown ? '' : 'not '}in the tree',
          );
        }
        expect(
          find.descendant(of: _list, matching: find.text(_body(ReviewBadge.values[shown]))),
          findsOneWidget,
          reason: '$step: the note is in the scroll view',
        );
        expect(find.byType(NoteBlock), findsNothing, reason: '$step: no bar and badge block');
        _expectTitle(tester, ReviewBadge.values[shown], step);
        _expectFlush(tester, _body(ReviewBadge.values[shown]), step);
        expect(_underlined(tester, 5), [shown], reason: '$step: the underlined tab');
        expect(_selected(tester, 5), [shown], reason: '$step: the tab announced as selected');

        final list = tester.getRect(_list);
        final tabs = tester.getRect(_tabs);
        final close = tester.getRect(_close);
        expect(
          tabs.top,
          greaterThanOrEqualTo(list.bottom),
          reason: '$step: the tab row is below the note: note $list, tabs $tabs',
        );
        expect(
          close.top,
          greaterThanOrEqualTo(tabs.bottom),
          reason: '$step: Close is below the tab row: tabs $tabs, button $close',
        );
        _expectCloseAtTheBottom(tester, step);
      }
      handle.dispose();
    },
  );

  testWidgets('a card with one note shows no tabs, and Close sits under the note', (
    tester,
  ) async {
    await _pump(tester, [_note(ReviewBadge.tip, 'One note.')]);
    expect(_tabs, findsNothing, reason: 'no tab row');
    expect(_tab(0), findsNothing, reason: 'no tab');
    expect(find.text('One note.'), findsOneWidget, reason: 'the note');
    final handle = tester.ensureSemantics();
    _expectTitle(tester, ReviewBadge.tip, 'one note');
    handle.dispose();
    _expectFlush(tester, 'One note.', 'one note');
    expect(
      tester.getRect(_close).top,
      greaterThanOrEqualTo(tester.getRect(_list).bottom),
      reason: 'Close is below the note',
    );
    _expectCloseAtTheBottom(tester, 'one note');
  });

  testWidgets(
    'a long note scrolls on its own while the tabs and Close stay in place, and a tab shows its note from the top',
    (tester) async {
      await _pump(tester, [
        _note(ReviewBadge.note, _longBody),
        _note(ReviewBadge.warning, 'Short two.'),
        _note(ReviewBadge.tip, '$_longBody end'),
      ]);
      expect(
        tester.getRect(_sheet).height,
        320,
        reason: 'fixture: the sheet takes all the height it may',
      );
      final tabs = tester.getRect(_tabs);
      final close = tester.getRect(_close);
      _expectCloseAtTheBottom(tester, 'at rest');

      expect(_position(tester).maxScrollExtent, greaterThan(0), reason: 'fixture: note 0 scrolls');
      await tester.drag(_list, const Offset(0, -200));
      await tester.pumpAndSettle();
      expect(_position(tester).pixels, greaterThan(0), reason: 'a drag scrolls the note');
      expect(tester.getRect(_tabs), tabs, reason: 'the tab row did not move');
      expect(tester.getRect(_close), close, reason: 'Close did not move');
      expect(_underlined(tester, 3), [0], reason: 'a scroll leaves the underline alone');

      await tester.tap(_tab(2));
      await tester.pump();
      expect(find.text('$_longBody end'), findsOneWidget, reason: 'tab 2 shows note 2');
      expect(_position(tester).maxScrollExtent, greaterThan(0), reason: 'fixture: note 2 scrolls');
      expect(_position(tester).pixels, 0, reason: 'note 2 starts at its top');
      expect(tester.getRect(_tabs), tabs, reason: 'the tab row keeps its place across long notes');
      expect(tester.getRect(_close), close, reason: 'Close keeps its place across long notes');

      await tester.tap(_tab(1));
      await tester.pump();
      expect(find.text('Short two.'), findsOneWidget, reason: 'tab 1 shows note 1');
      expect(_position(tester).maxScrollExtent, 0, reason: 'a short note does not scroll');
      _expectCloseAtTheBottom(tester, 'short note');
    },
  );

  testWidgets(
    'law: a note that continues below the edge of the sheet shows the '
    'more-below hint until it is scrolled to its end',
    (tester) async {
      await _pump(tester, [
        _note(ReviewBadge.note, _longBody),
        _note(ReviewBadge.warning, 'Short two.'),
      ]);
      double hint() => tester
          .widget<AnimatedOpacity>(
            find.descendant(
              of: _sheet,
              matching: find.byKey(const ValueKey('more-below')),
            ),
          )
          .opacity;

      final end = _position(tester).maxScrollExtent;
      expect(end, greaterThan(100), reason: 'fixture: note 0 overflows by $end');
      expect(
        hint(),
        1,
        reason: 'long note at its top: offset ${_position(tester).pixels} of $end',
      );

      await tester.drag(_list, const Offset(0, -60));
      await tester.pumpAndSettle();
      expect(
        hint(),
        1,
        reason: 'long note part way: offset ${_position(tester).pixels} of $end',
      );

      _position(tester).jumpTo(end);
      await tester.pumpAndSettle();
      expect(
        hint(),
        0,
        reason: 'long note at its end: offset ${_position(tester).pixels} of $end',
      );

      await tester.tap(_tab(1));
      await tester.pumpAndSettle();
      expect(
        _position(tester).maxScrollExtent,
        0,
        reason: 'fixture: the short note does not scroll',
      );
      expect(hint(), 0, reason: 'short note: nothing is hidden');

      await tester.tap(_tab(0));
      await tester.pumpAndSettle();
      expect(
        (_position(tester).pixels, hint()),
        (0.0, 1.0),
        reason: 'back on the long note: it starts at its top with the hint',
      );
    },
  );

  testWidgets('renders: a plain note, a warning, and three notes on tab 2', (
    tester,
  ) async {
    const plain =
        'A Copy type is duplicated bit by bit, so the old binding stays '
        'usable after the assignment.';
    const warning =
        'Implementing Drop for a type rules out Copy for it: the compiler '
        'rejects a type that has both.';
    await _pump(tester, [_note(ReviewBadge.note, plain)]);
    await renderShot(tester, '4-note-plain');
    await _pump(tester, [_note(ReviewBadge.warning, warning)]);
    await renderShot(tester, '4-note-warning');
    await _pump(tester, [
      _note(ReviewBadge.note, plain),
      _note(ReviewBadge.tip, 'Clone is the explicit way to duplicate.'),
      _note(ReviewBadge.caution, warning),
    ]);
    await tester.tap(_tab(1));
    await tester.pumpAndSettle();
    expect(tester.widget<Text>(_title).data, 'Tip', reason: 'tab 2 of three');
    await renderShot(tester, '4-notes-three-second-tab');
  });

  testWidgets('Close closes the sheet', (tester) async {
    await _pump(tester, _five);
    await tester.tap(_close);
    await tester.pumpAndSettle();
    expect(_sheet, findsNothing, reason: 'a tap on Close pops the sheet');
  });
}

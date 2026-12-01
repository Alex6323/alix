import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/picker/picker_models.dart';
import 'package:alix_mobile/picker/picker_view.dart';
import 'package:alix_mobile/picker/picker_widgets.dart';
import 'package:alix_mobile/theme.dart';

PickerEntry _entry(String title, {int? at, bool mastered = false}) =>
    PickerEntry(
      title: title,
      path: '/d/$title',
      isWorkspace: false,
      canSetDeadline: false,
      due: true,
      canRecognize: true,
      isTrace: false,
      mastered: mastered,
      examDue: false,
      examable: false,
      locked: false,
      progressError: false,
      indent: 0,
      tree: '',
      lastActivityMs: at,
    );

void main() {
  testWidgets('Continue opens the latest row the screen shows, and that row '
      'alone carries the mark', (tester) async {
    final rows = [
      _entry('old', at: 1),
      _entry('mid', at: 5),
      _entry('done', at: 9, mastered: true),
    ];
    final paired = [_entry('far', at: 3)];
    for (final (label, hits, expected) in [
      ('the main list, its latest deck behind the Mastered row', null, 'mid'),
      ('a search showing two older rows', ['old', 'far'], 'far'),
      ('a search showing a row never studied', <String>[], null),
    ]) {
      final opened = <String>[];
      await tester.pumpWidget(
        MaterialApp(
          key: ValueKey(label),
          theme: alixDark(),
          home: PickerView(
            entries: rows,
            deadline: null,
            isRoot: true,
            isMasteredView: false,
            leading: const SizedBox.shrink(),
            onOpenEntry: (_) {},
            onOpenMastered: (_) {},
            onAddTutorial: () {},
            pairedLabel: 'server',
            pairedEntries: paired,
            onOpenSearch: () {},
            searchOpen: hits != null,
            isSearching: hits != null,
            searchHits: hits == null
                ? null
                : [
                    for (final entry in [...rows, ...paired])
                      if (hits.contains(entry.title))
                        PickerSearchHit(root: '/d', entry: entry),
                    PickerSearchHit(root: '/d', entry: _entry('new')),
                  ],
            onOpenSearchHit: (hit) => opened.add(hit.entry.title),
            onOpenLast: (entry, {required paired}) => opened.add(entry.title),
          ),
        ),
      );
      final marked = [
        for (final row in tester.widgetList<PickerDeckRow>(
          find.byType(PickerDeckRow),
        ))
          if (row.isLast) row.entry.title,
      ];
      final item = tester.widget<InkWell>(find.byKey(const Key('bar-continue')));
      item.onTap?.call();
      expect(
        [marked, opened],
        [
          [?expected],
          [?expected],
        ],
        reason: label,
      );
    }
  });
}

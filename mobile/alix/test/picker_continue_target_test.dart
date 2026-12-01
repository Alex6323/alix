import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/picker/picker_models.dart';
import 'package:alix_mobile/picker/picker_view.dart';
import 'package:alix_mobile/picker/picker_widgets.dart';
import 'package:alix_mobile/theme.dart';

PickerEntry _entry(String title, {int? at, bool continuable = true}) =>
    PickerEntry(
      title: title,
      path: '/d/$title',
      isWorkspace: false,
      canSetDeadline: false,
      due: true,
      canRecognize: true,
      isTrace: false,
      mastered: false,
      examDue: false,
      examable: false,
      locked: false,
      progressError: false,
      indent: 0,
      tree: '',
      lastActivityMs: at,
      continuable: continuable,
    );

void main() {
  testWidgets('the latest row the screen shows alone carries the mark, and '
      'Continue opens it unless its remembered launch has no cards', (
    tester,
  ) async {
    final rows = [
      _entry('old', at: 1),
      _entry('mid', at: 5),
      _entry('done', at: 9, continuable: false),
    ];
    final paired = [_entry('far', at: 3)];
    for (final (label, hits, marked, opens) in [
      ('the main list, its latest deck with nothing to continue', null, 'done', null),
      ('a search showing two older rows', ['old', 'far'], 'far', 'far'),
      ('a search showing a row never studied', <String>[], null, null),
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
            leading: const SizedBox.shrink(),
            onOpenEntry: (_) {},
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
            onOpenLast: (entry, {required paired, hitRoot}) =>
                opened.add(entry.title),
          ),
        ),
      );
      final markedRows = [
        for (final row in tester.widgetList<PickerDeckRow>(
          find.byType(PickerDeckRow),
        ))
          if (row.isLast) row.entry.title,
      ];
      final item = tester.widget<InkWell>(find.byKey(const Key('bar-continue')));
      item.onTap?.call();
      expect(
        [markedRows, opened],
        [
          [?marked],
          [?opens],
        ],
        reason: label,
      );
    }
  });
}

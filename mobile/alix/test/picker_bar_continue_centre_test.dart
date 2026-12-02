import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/picker/picker_view.dart';
import 'package:alix_mobile/theme.dart';

void main() {
  testWidgets(
    'law: Continue sits on the centre line of the bar whichever other items show',
    (tester) async {
      tester.view.physicalSize = const Size(1080, 2280);
      tester.view.devicePixelRatio = 3.0;
      addTearDown(tester.view.reset);
      for (final (label, search, desktop, sync, add, left) in [
        ('alone', false, false, false, false, <String>[]),
        ('search', true, false, false, false, ['bar-search']),
        ('search, add', true, false, false, true, ['bar-search']),
        ('search, sync, add', true, false, true, true, ['bar-search', 'bar-sync']),
        ('all four', true, true, true, true, ['bar-search', 'bar-desktop']),
      ]) {
        await tester.pumpWidget(
          MaterialApp(
            theme: alixDark(),
            home: PickerView(
              entries: const [],
              deadline: null,
              isRoot: true,
              onOpenEntry: (_) {},
              onAddTutorial: () {},
              onOpenSearch: search ? () {} : null,
              onSwitchDesktop: desktop ? () {} : null,
              onSyncAll: sync ? () {} : null,
              onNew: add ? () {} : null,
              onOpenLast: (entry, {required paired, hitRoot}) {},
            ),
          ),
        );
        final item = find.byKey(const Key('bar-continue'));
        expect(tester.getCenter(item).dx, 180, reason: '$label: Continue is centred');
        final leftOfIt = [
          for (final key in ['bar-search', 'bar-desktop', 'bar-sync', 'bar-new'])
            if (find.byKey(Key(key)).evaluate().isNotEmpty &&
                tester.getCenter(find.byKey(Key(key))).dx < 180)
              key,
        ];
        expect(leftOfIt, left, reason: '$label: the items left of Continue');
      }
    },
  );
}

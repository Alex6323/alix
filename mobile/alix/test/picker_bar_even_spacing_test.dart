import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/picker/picker_view.dart';
import 'package:alix_mobile/theme.dart';

void main() {
  testWidgets(
    'law: the bar items are equally spaced and Continue takes the middle place',
    (tester) async {
      tester.view.physicalSize = const Size(1080, 2280);
      tester.view.devicePixelRatio = 3.0;
      addTearDown(tester.view.reset);
      for (final (label, search, desktop, sync, add, order) in [
        ('alone', false, false, false, false, ['continue']),
        ('search', true, false, false, false, ['search', 'continue']),
        ('search, add', true, false, false, true, ['search', 'continue', 'new']),
        (
          'search, sync, add',
          true,
          false,
          true,
          true,
          ['search', 'sync', 'continue', 'new'],
        ),
        (
          'all four',
          true,
          true,
          true,
          true,
          ['search', 'desktop', 'continue', 'sync', 'new'],
        ),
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
        final slot = 360 / order.length;
        expect(
          [
            for (final key in order)
              tester.getCenter(find.byKey(Key('bar-$key'))).dx,
          ],
          [for (var i = 0; i < order.length; i++) slot * i + slot / 2],
          reason: '$label: glyph centres, left to right, one slot apart',
        );
      }
    },
  );
}

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/picker/picker_view.dart';
import 'package:alix_mobile/theme.dart';

void main() {
  testWidgets(
    'law: the five bar items are equally spaced whatever is set, and Continue takes the middle place',
    (tester) async {
      tester.view.physicalSize = const Size(1080, 2280);
      tester.view.devicePixelRatio = 3.0;
      addTearDown(tester.view.reset);
      const order = ['search', 'desktop', 'continue', 'sync', 'new'];
      for (final (label, search, desktop, sync, add) in [
        ('nothing set', false, false, false, false),
        ('search', true, false, false, false),
        ('search, add', true, false, false, true),
        ('search, sync, add', true, false, true, true),
        ('all four', true, true, true, true),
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
              onSync: sync ? () {} : null,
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

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/picker/picker_models.dart';
import 'package:alix_mobile/picker/picker_view.dart';
import 'package:alix_mobile/picker/picker_widgets.dart';
import 'package:alix_mobile/theme.dart';

PickerEntry _row(String title) => PickerEntry(
  title: title,
  path: '/d/$title',
  isWorkspace: true,
  canSetDeadline: false,
  due: false,
  canRecognize: false,
  isTrace: false,
  mastered: false,
  examDue: false,
  examable: false,
  locked: false,
  progressError: false,
  indent: 0,
  tree: '',
);

void main() {
  testWidgets(
    'a list whose rows all fit does not scroll, so no row slides under the pinned heading',
    (tester) async {
      Future<void> pump(double height) async {
        tester.view.physicalSize = Size(360, height);
        tester.view.devicePixelRatio = 1;
        await tester.pumpWidget(
          MaterialApp(
            theme: alixDark(),
            home: PickerView(
              entries: const [],
              deadline: null,
              isRoot: true,
              onOpenEntry: (_) {},
              onAddTutorial: () {},
              pairedLabel: 'srv',
              pairedEntries: [for (var i = 0; i < 9; i++) _row('far $i')],
              onOpenPairedEntry: (_) {},
            ),
          ),
        );
      }

      addTearDown(tester.view.reset);
      await pump(2000);
      final lastRowBottom = tester
          .getBottomLeft(find.byType(PickerDeckRow).last)
          .dy;
      for (final (spare, scrolls) in [(10.0, false), (-10.0, true)]) {
        await pump(lastRowBottom + spare + PickerBottomBar.height);
        final position = tester
            .state<ScrollableState>(find.byType(Scrollable).first)
            .position;
        expect(
          position.maxScrollExtent > 0,
          scrolls,
          reason:
              'the last row ends $spare px above the viewport bottom, '
              'scroll extent ${position.maxScrollExtent}',
        );
      }
    },
  );
}

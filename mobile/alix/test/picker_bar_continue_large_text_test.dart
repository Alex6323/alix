import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/picker/picker_view.dart';
import 'package:alix_mobile/theme.dart';

void main() {
  testWidgets('Continue remains visibly legible at text scale 2', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(360, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(
      MaterialApp(
        theme: alixDark(),
        builder: (context, child) => MediaQuery(
          data: MediaQuery.of(
            context,
          ).copyWith(textScaler: TextScaler.linear(2)),
          child: child!,
        ),
        home: PickerView(
          entries: const [],
          deadline: null,
          isRoot: true,
          onOpenEntry: (_) {},
          onAddTutorial: () {},
          onOpenSearch: () {},
          onOpenLast: (entry, {required paired, hitRoot}) {},
        ),
      ),
    );

    final paragraph = tester.renderObject<RenderParagraph>(
      find.text('Continue'),
    );
    expect(paragraph.didExceedMaxLines, isFalse);
  });
}

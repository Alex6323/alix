import 'package:flutter/material.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/picker/picker_view.dart';
import 'package:alix_mobile/theme.dart';

void main() {
  Widget app({double textScale = 1}) {
    return MaterialApp(
      theme: alixDark(),
      builder: (context, child) => MediaQuery(
        data: MediaQuery.of(
          context,
        ).copyWith(textScaler: TextScaler.linear(textScale)),
        child: child!,
      ),
      home: PickerView(
        entries: const [],
        deadline: null,
        isRoot: true,
        menu: [
          (label: 'Theme', icon: Icons.palette_outlined, onSelected: () {}),
          (label: 'Tutorial', icon: Icons.school_outlined, onSelected: () {}),
          (
            label: 'Support Alix',
            icon: Icons.favorite_border,
            onSelected: () {},
          ),
          (label: 'Settings', icon: Icons.settings_outlined, onSelected: () {}),
        ],
        onOpenEntry: (_) {},
        onAddTutorial: () {},
      ),
    );
  }

  Future<void> openMenu(WidgetTester tester) async {
    await tester.tap(find.byKey(const Key('picker-menu')));
    await tester.pumpAndSettle();
  }

  testWidgets('menu labels fit a 360 logical-pixel phone at text scale 2', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(360, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(app(textScale: 2));
    await openMenu(tester);

    expect(tester.takeException(), isNull);
    expect(find.text('Support Alix'), findsOneWidget);
  });

  testWidgets('each menu row announces its text exactly once', (tester) async {
    final semantics = tester.ensureSemantics();

    await tester.pumpWidget(app());
    await openMenu(tester);

    final nodes = <SemanticsNode>[];
    void collect(SemanticsNode node) {
      nodes.add(node);
      node.visitChildren((child) {
        collect(child);
        return true;
      });
    }

    collect(tester.binding.renderViews.first.owner!.semanticsOwner!.rootSemanticsNode!);
    final menuItems = nodes
        .where((node) => node.getSemanticsData().role == SemanticsRole.menuItem)
        .map((node) => node.label)
        .toList();
    expect(menuItems, ['Theme', 'Tutorial', 'Support Alix', 'Settings']);
    semantics.dispose();
  });
}

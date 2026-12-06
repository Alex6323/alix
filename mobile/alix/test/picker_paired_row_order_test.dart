import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/picker/picker_models.dart';
import 'package:alix_mobile/picker/picker_view.dart';
import 'package:alix_mobile/sync_client.dart';
import 'package:alix_mobile/theme.dart';

PickerEntry _pulled(String title, {bool workspace = false}) => PickerEntry(
  title: title,
  path: '/paired/$title',
  isWorkspace: workspace,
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
);

SyncEntry _available(String name, {bool workspace = false}) => SyncEntry(
  name: name,
  kind: workspace ? 'workspace' : 'deck',
  members: 1,
  unpackedBytes: 10,
  fingerprint: 'f',
  leftOut: const [],
);

void main() {
  testWidgets('the paired section lists workspaces first, then decks, each '
      'by the name shown, whether pulled or not', (tester) async {
    tester.view.physicalSize = const Size(1080, 3000);
    tester.view.devicePixelRatio = 3.0;
    addTearDown(tester.view.reset);
    final cases =
        <(String, List<PickerEntry>, List<SyncEntry>, List<String>)>[
          (
            'a pulled deck and a workspace never pulled',
            [_pulled('Zulu pulled deck')],
            [_available('Alpha workspace', workspace: true)],
            ['Alpha workspace', 'Zulu pulled deck'],
          ),
          (
            'both kinds on both sides, mixed case',
            [_pulled('Beta', workspace: true), _pulled('delta')],
            [
              _available('Gamma', workspace: true),
              _available('alpha', workspace: true),
              _available('Echo.md'),
              _available('charlie.md'),
            ],
            ['alpha', 'Beta', 'Gamma', 'charlie.md', 'delta', 'Echo.md'],
          ),
          (
            'numbers in names count as numbers',
            [_pulled('Unit 9')],
            [_available('Unit 10.md'), _available('Unit 2.md')],
            ['Unit 2.md', 'Unit 9', 'Unit 10.md'],
          ),
        ];
    for (final (label, pulled, available, expected) in cases) {
      final opened = <String>[];
      final pulls = <String>[];
      await tester.pumpWidget(
        MaterialApp(
          key: ValueKey(label),
          theme: alixDark(),
          home: PickerView(
            entries: const [],
            deadline: null,
            isRoot: true,
            onOpenEntry: (_) {},
            onAddTutorial: () {},
            pairedLabel: 'server',
            pairedEntries: pulled,
            onOpenPairedEntry: (entry) => opened.add(entry.title),
            availableEntries: available,
            onPullAvailable: pulls.add,
          ),
        ),
      );
      final shown = [...expected]
        ..sort(
          (a, b) => tester
              .getTopLeft(find.text(a))
              .dy
              .compareTo(tester.getTopLeft(find.text(b)).dy),
        );
      expect(shown, expected, reason: '$label: order on screen');

      for (final name in expected) {
        await tester.tap(find.text(name));
        await tester.pump();
      }
      expect(
        [opened, pulls],
        [
          [
            for (final name in expected)
              if (pulled.any((entry) => entry.title == name)) name,
          ],
          [
            for (final name in expected)
              if (available.any((entry) => entry.name == name)) name,
          ],
        ],
        reason: '$label: a tap reaches the row it was made on',
      );
    }
  });
}

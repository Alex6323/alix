// The picker's one-line sync status after a cycle that could not run: a
// plain sentence, never the thrown error's text. Driven through the real
// PickerScreen with a FakeSyncPort whose listing throws what dart:io throws
// against a desktop that is off.
import 'dart:async';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/bootstrap.dart';
import 'package:alix_mobile/bridge/sync_bridge.dart' as sync_bridge;
import 'package:alix_mobile/picker_screen.dart';
import 'package:alix_mobile/server_client.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';
import 'package:alix_mobile/sync/sync_sheet.dart';
import 'package:alix_mobile/theme.dart';

import 'support/app_fonts.dart';
import 'support/fake_server_client.dart';
import 'support/fake_sync_port.dart';
import 'support/picker_listing.dart';

const _rootId = 'root-test0000000000000000000000';
const _unreachable = 'Sync failed: the server is unreachable.';
const _unknown = 'Sync failed. Try again.';

final _rows = <(String, Object, String)>[
  (
    'refused',
    const SocketException(
      'Connection refused',
      osError: OSError('Connection refused', 111),
      port: 7777,
    ),
    _unreachable,
  ),
  (
    'connect timeout',
    const SocketException('HTTP connection timed out after 0:00:03.000000'),
    _unreachable,
  ),
  (
    'no route',
    const SocketException('No route to host', osError: OSError('No route to host', 113)),
    _unreachable,
  ),
  (
    'closed mid-answer',
    const HttpException('Connection closed before full header was received'),
    _unreachable,
  ),
  ('timeout', TimeoutException('no answer', const Duration(seconds: 3)), _unreachable),
  ('handshake', const HandshakeException('wrong version number'), _unreachable),
  ('anything else', StateError('Bad state: no element'), _unknown),
];

void main() {
  setUp(answerPathProvider);
  setUpAll(() async {
    await RustLib.init();
    await loadAppFonts();
  });

  Directory tempDir(String prefix) {
    final dir = Directory.systemTemp.createTempSync(prefix);
    addTearDown(() {
      if (dir.existsSync()) dir.deleteSync(recursive: true);
    });
    return dir;
  }

  for (final (name, thrown, expected) in _rows) {
    testWidgets('a sync that fails ($name) leaves one plain line that fits', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1080, 2280);
      tester.view.devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      final support = tempDir('alix-sync-failure-support-');
      const config = ServerConfig(
        host: '127.0.0.1',
        port: 7777,
        token: 'abc',
        rootId: _rootId,
      );
      await savePairing(config, support: support);
      final root = Directory(
        sync_bridge.pairedRootDirFor(support: support.path, rootId: _rootId),
      )..createSync(recursive: true);
      final port = FakeSyncPort(rootId: _rootId, rootDir: root.path);
      port.entriesImpl = () async => throw thrown;

      await tester.pumpWidget(
        MaterialApp(
          theme: alixDark(),
          home: PickerScreen(
            key: UniqueKey(),
            root: tempDir('alix-sync-failure-phone-').path,
            supportDir: support,
            currentThemeId: 'dark',
            onSetTheme: (_) async {},
            buildClient: (_) => FakeServerClient(versionReply: minServerVersion),
            buildSyncPort: (_, _) => port,
          ),
        ),
      );
      await settlePicker(tester);

      final status = find.descendant(
        of: find.byKey(const Key('sync-status')),
        matching: find.byType(Text),
      );
      expect(
        status,
        findsOneWidget,
        reason: '$name: the failed launch cycle leaves a status line',
      );
      final shown = tester.widget<Text>(status).data;
      expect(
        shown,
        expected,
        reason: '$name: $thrown is shown as "$shown", wanted "$expected"',
      );
      final paragraph = tester.renderObject<RenderParagraph>(
        find.descendant(of: status, matching: find.byType(RichText)),
      );
      expect(
        paragraph.didExceedMaxLines,
        isFalse,
        reason:
            '$name: "$shown" is cut at ${paragraph.size.width} px on a '
            '360 px phone',
      );

      await tester.tap(find.byKey(const Key('sync-status')));
      await tester.pumpAndSettle();
      expect(
        find.descendant(
          of: find.byType(SyncReportSheet),
          matching: find.text(expected),
        ),
        findsOneWidget,
        reason: '$name: the report sheet repeats the same line "$expected"',
      );
    });
  }
}

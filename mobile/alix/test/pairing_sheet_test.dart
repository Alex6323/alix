// Widget tests for the pairing sheet (PickerScreen's Settings page ->
// "Connected devices"), driven with an injected fake ServerClient and a
// real temp support Directory (settings.json). PickerScreen's own listing
// calls the real bridge in initState, so RustLib.init() is required to
// mount it at all, same as bridge_test.dart's own screens.
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:alix_mobile/bootstrap.dart';
import 'package:alix_mobile/picker_screen.dart';
import 'package:alix_mobile/server_client.dart';
import 'package:alix_mobile/src/rust/frb_generated.dart';

import 'support/fake_server_client.dart';
import 'support/picker_listing.dart';

void main() {
  setUp(answerPathProvider);
  setUpAll(() async => RustLib.init());

  Directory temp(String prefix) {
    final dir = Directory.systemTemp.createTempSync(prefix);
    addTearDown(() {
      if (dir.existsSync()) dir.deleteSync(recursive: true);
    });
    return dir;
  }

  Directory decksRoot() {
    final root = Directory.systemTemp.createTempSync('alix-pairing-decks-');
    addTearDown(() => root.deleteSync(recursive: true));
    return root;
  }

  Future<void> openPairSheet(
    WidgetTester tester, {
    required Directory support,
    required ServerClient Function(ServerConfig) buildClient,
  }) async {
    await tester.pumpWidget(MaterialApp(
      home: PickerScreen(
        root: decksRoot().path,
        onSetTheme: (_) async {},
        supportDir: support,
        buildClient: buildClient,
      ),
    ));
    await settlePicker(tester);
    await tester.tap(find.byKey(const Key('picker-menu')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Connected devices'));
    await tester.pumpAndSettle();
  }

  testWidgets('an unparsable paste shows an inline parse-error message', (tester) async {
    final support = temp('alix-support-');
    await openPairSheet(
      tester,
      support: support,
      buildClient: (_) => FakeServerClient(versionReply: '0.6.0'),
    );

    await tester.enterText(find.byKey(const ValueKey('pairing-url-field')), 'not a url at all');
    await tester.tap(find.text('Pair'));
    await tester.pumpAndSettle();

    expect(find.textContaining('does not look like an alix pairing URL'), findsOneWidget);
  });

  testWidgets('no reply from the probe shows the no-alix inline message', (tester) async {
    final support = temp('alix-support-');
    await openPairSheet(
      tester,
      support: support,
      buildClient: (_) => FakeServerClient(versionReply: null),
    );

    await tester.enterText(
      find.byKey(const ValueKey('pairing-url-field')),
      'http://192.168.1.9:7777/?token=abc123',
    );
    await tester.tap(find.text('Pair'));
    await tester.pumpAndSettle();

    expect(find.textContaining('no alix answered at 192.168.1.9:7777'), findsOneWidget);
  });

  testWidgets('a refused token shows its own inline message and persists nothing', (tester) async {
    final support = temp('alix-support-');
    await openPairSheet(
      tester,
      support: support,
      buildClient: (_) => FakeServerClient(expireOnVersion: true),
    );

    await tester.enterText(
      find.byKey(const ValueKey('pairing-url-field')),
      'http://192.168.1.9:7777/?token=stale00',
    );
    await tester.tap(find.text('Pair'));
    await tester.pumpAndSettle();

    expect(
      find.text('alix answered but refused this token. '
          'Copy a fresh pairing URL from the server.'),
      findsOneWidget,
    );
    expect(readActivePairing(support), isNull, reason: 'a refused token must not persist');
  });

  testWidgets('an older server version shows the too-old inline message', (tester) async {
    final support = temp('alix-support-');
    await openPairSheet(
      tester,
      support: support,
      buildClient: (_) => FakeServerClient(versionReply: '0.5.0'),
    );

    await tester.enterText(
      find.byKey(const ValueKey('pairing-url-field')),
      'http://192.168.1.9:7777/?token=abc123',
    );
    await tester.tap(find.text('Pair'));
    await tester.pumpAndSettle();

    expect(
      find.textContaining('alix 0.5.0 found, this app needs 0.6.0 or newer'),
      findsOneWidget,
    );
  });

  testWidgets('a successful pair persists the config, keyed by root_id, and shows a SnackBar',
      (tester) async {
    final support = temp('alix-support-');
    await openPairSheet(
      tester,
      support: support,
      buildClient: (_) => FakeServerClient(versionReply: '0.6.0', rootIdReply: 'root-abc00000000000000000000000'),
    );

    await tester.enterText(
      find.byKey(const ValueKey('pairing-url-field')),
      'http://desktop.local:7777/?token=abc123',
    );
    await tester.tap(find.text('Pair'));
    await tester.pumpAndSettle();

    expect(find.textContaining('Paired with desktop.local'), findsOneWidget);

    final saved = readActivePairing(support);
    expect(
      saved,
      const ServerConfig(
        host: 'desktop.local',
        port: 7777,
        token: 'abc123',
        rootId: 'root-abc00000000000000000000000',
      ),
    );
  });

  testWidgets('a server whose root_id is not root- plus 26 Crockford characters is refused',
      (tester) async {
    final support = temp('alix-support-');
    await openPairSheet(
      tester,
      support: support,
      buildClient: (_) => FakeServerClient(versionReply: '0.6.0', rootIdReply: 'root-abc'),
    );

    await tester.enterText(
      find.byKey(const ValueKey('pairing-url-field')),
      'http://desktop.local:7777/?token=abc123',
    );
    await tester.tap(find.text('Pair'));
    await tester.pumpAndSettle();

    expect(find.textContaining("this server's root id is malformed"), findsOneWidget);
    expect(readActivePairing(support), isNull);
  });

  testWidgets('a server whose /api/version carries no root_id is refused', (tester) async {
    final support = temp('alix-support-');
    await openPairSheet(
      tester,
      support: support,
      buildClient: (_) => FakeServerClient(versionReply: '0.6.0', rootIdReply: null),
    );

    await tester.enterText(
      find.byKey(const ValueKey('pairing-url-field')),
      'http://desktop.local:7777/?token=abc123',
    );
    await tester.tap(find.text('Pair'));
    await tester.pumpAndSettle();

    expect(
      find.textContaining("this server's alix is older than this app's sync"),
      findsOneWidget,
    );
    expect(readActivePairing(support), isNull, reason: 'a refused server must not persist');
  });

  testWidgets('the sheet names a paired server that reported a name', (tester) async {
    final support = temp('alix-support-');
    const config = ServerConfig(host: 'desktop.local', port: 7777, token: 'abc123', rootId: 'root-abc00000000000000000000000');
    await savePairing(config, support: support);
    rememberPairingName(support, config.rootId, 'rust@anna-laptop');

    await openPairSheet(
      tester,
      support: support,
      buildClient: (_) => FakeServerClient(versionReply: null),
    );

    expect(find.text('Paired with rust@anna-laptop'), findsOneWidget);
  });

  testWidgets('Unpair removes the setting and shows a SnackBar', (tester) async {
    final support = temp('alix-support-');
    const config = ServerConfig(host: 'desktop.local', port: 7777, token: 'abc123', rootId: 'root-abc00000000000000000000000');
    await savePairing(config, support: support);

    await openPairSheet(
      tester,
      support: support,
      buildClient: (_) => FakeServerClient(versionReply: '0.6.0'),
    );

    expect(find.textContaining('Paired with desktop.local:7777'), findsOneWidget);
    await tester.tap(find.text('Unpair'));
    await tester.pumpAndSettle();

    expect(find.textContaining('Unpaired'), findsOneWidget);
    expect(readActivePairing(support), isNull);
  });
}

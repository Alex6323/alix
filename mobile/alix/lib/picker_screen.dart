import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:path_provider/path_provider.dart';

import 'package:alix_mobile/bootstrap.dart';
import 'package:alix_mobile/bridge/bridge_error.dart';
import 'package:alix_mobile/build_info.dart';
import 'package:alix_mobile/bridge/exam_bridge.dart' as exam_bridge;
import 'package:alix_mobile/bridge/picker_bridge.dart';
import 'package:alix_mobile/bridge/sync_bridge.dart' as sync_bridge;
import 'package:alix_mobile/exam_handoff.dart';
import 'package:alix_mobile/exam_screen.dart';
import 'package:alix_mobile/exam_sittings.dart';
import 'package:alix_mobile/folder_browser.dart';
import 'package:alix_mobile/pairing_sheet.dart';
import 'package:alix_mobile/picker/generate_controller.dart';
import 'package:alix_mobile/picker/generate_sheet.dart';
import 'package:alix_mobile/picker/last_deck.dart';
import 'package:alix_mobile/picker/picker_controller.dart';
import 'package:alix_mobile/picker/picker_models.dart';
import 'package:alix_mobile/picker/picker_port.dart';
import 'package:alix_mobile/picker/picker_view.dart';
import 'package:alix_mobile/picker/picker_widgets.dart';
import 'package:alix_mobile/platform_access.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review_screen.dart';
import 'package:alix_mobile/server_client.dart';
import 'package:alix_mobile/settings_screen.dart';
import 'package:alix_mobile/sync/root_switcher_sheet.dart';
import 'package:alix_mobile/sync/sync_controller.dart';
import 'package:alix_mobile/sync/sync_models.dart';
import 'package:alix_mobile/sync/sync_port.dart';
import 'package:alix_mobile/sync/sync_sheet.dart';
import 'package:alix_mobile/theme.dart';
import 'package:alix_mobile/trace_screen.dart';
import 'package:alix_mobile/walk_screen.dart';

class PickerScreen extends StatefulWidget {
  const PickerScreen({
    super.key,
    required this.root,
    this.dir,
    this.title,
    this.device,
    this.access,
    this.currentThemeId,
    this.onSetTheme,
    this.supportDir,
    this.buildClient,
    this.generatePollInterval,
    this.syncController,
    this.buildSyncPort,
    this.isPairedSubtree = false,
    this.isPushedRoute = false,
    this.hasWorkspaceSheet = false,
    this.openDeckPath,
  }) : masteredEntries = null;

  const PickerScreen.mastered({
    super.key,
    required this.root,
    required List<PickerEntry> entries,
    this.device,
    this.syncController,
  }) : masteredEntries = entries,
       dir = null,
       title = null,
       access = null,
       currentThemeId = null,
       onSetTheme = null,
       supportDir = null,
       buildClient = null,
       generatePollInterval = null,
       buildSyncPort = null,
       isPairedSubtree = false,
       isPushedRoute = true,
       hasWorkspaceSheet = false,
       openDeckPath = null;

  final String root;
  final String? dir;
  final String? title;
  final String? device;
  final PlatformAccess? access;
  final String? currentThemeId;
  final Future<void> Function(String?)? onSetTheme;
  final Directory? supportDir;
  final ServerClient Function(ServerConfig)? buildClient;
  final Duration? generatePollInterval;
  final List<PickerEntry>? masteredEntries;

  /// The active paired root's sync controller, forwarded from the
  /// screen that first built it (the root mount or a root switch) down
  /// through a drill-in or the mastered view, so every depth shares one
  /// running cycle rather than each starting its own. Null while unpaired
  /// or showing a root that is not the paired one.
  final SyncController? syncController;

  /// Builds the port a freshly-mounted screen's sync controller talks to.
  /// Tests inject a fake; the real bridge otherwise.
  final SyncPort Function(ServerConfig config, String rootDir)? buildSyncPort;

  /// Whether [root] (and [dir], when set) is the active paired desktop's
  /// tree rather than the phone's own: a drill-in forwards this from
  /// whichever section its parent row came from. False for the root
  /// screen's own phone-own list and for the mastered view.
  final bool isPairedSubtree;

  /// Whether this instance was reached via [Navigator.push] (a drill-in or
  /// the mastered view), so its app bar owes a real back button. False only
  /// for the one instance `main.dart` mounts as `home:`. `Navigator.of
  /// (context).canPop()` is not a substitute: it answers for the whole
  /// stack, not for this route, and reads true on the root screen too
  /// while an unrelated route above it is still popping.
  final bool isPushedRoute;

  /// Whether [dir] is a workspace whose settings this screen may change: one
  /// with a manifest, and under a paired root only a top-level one, since
  /// the desktop takes a deadline for no other.
  final bool hasWorkspaceSheet;

  /// A deck among this screen's entries whose launch sheet opens once they
  /// are listed.
  final String? openDeckPath;

  @override
  State<PickerScreen> createState() => _PickerScreenState();
}

class _PickerScreenState extends State<PickerScreen> {
  late final PickerPort _port;
  late final PickerController _controller;
  SyncController? _syncController;
  bool _hasPairings = false;
  final _rootBar = ValueNotifier<({bool otherDesktops, LastDeck? last})>((
    otherDesktops: false,
    last: null,
  ));

  /// The active pairing's directory on disk, set once `_loadPairing`
  /// resolves it at the root screen; null while unpaired.
  String? _pairedDir;

  /// The active pairing's label for the paired section's group heading: the
  /// desktop's launch profile once `/api/version` names one, and the address
  /// dialled until then or when it has none. Null alongside [_pairedDir].
  String? _pairedLabel;

  /// Every port-binding field of the pairing [_syncController] was built
  /// for (root-screen-owned instances only): scheme, host, port, token,
  /// and root id. Two served roots can deliberately share one configured
  /// token, so the token alone is not enough identity; a re-pair that
  /// changes any of these fields must rebuild the port and controller, not
  /// keep dialing the stale endpoint or root.
  ({String scheme, String host, int port, String token, String rootId})?
  _syncControllerKey;
  ({String scheme, String host, int port, String token, String rootId})?
  _examClientKey;
  ServerClient? _examStateClient;
  ExamHandoff? _examHandoff;
  StartedSittings? _sittings;
  String? _examRootDir;
  Timer? _examPollTimer;
  bool _examPollInFlight = false;
  bool _examPollPaused = false;
  final _remoteExamSlot = ValueNotifier<({RemoteExam? exam, DateTime polledAt})>(
    (exam: null, polledAt: DateTime.now()),
  );
  final _examNotice = ValueNotifier<({String deck, String text})?>(null);
  final _heldNotice = ValueNotifier<({String deck, String text})?>(null);
  final _heldChanged = ValueNotifier<int>(0);
  ({String deck, StartedSitting record, Future<void> Function() resume})?
  _blockedClaim;
  var _examStartInFlight = false;
  RemoteExam? get _remoteExam => _remoteExamSlot.value.exam;
  set _remoteExam(RemoteExam? exam) =>
      _remoteExamSlot.value = (exam: exam, polledAt: DateTime.now());
  int _examSlotEpoch = 0;

  @override
  void initState() {
    super.initState();
    _port = const PickerBridge();
    _controller = PickerController(
      port: _port,
      root: widget.root,
      dir: widget.dir,
      masteredEntries: widget.masteredEntries,
    );
    final forwarded = widget.syncController;
    if (forwarded != null) _attachSyncController(forwarded);
    if (widget.openDeckPath != null) {
      _controller.addListener(_openRequestedDeck);
    }
    _loadPairing();
  }

  @override
  void dispose() {
    _examPollTimer?.cancel();
    _remoteExamSlot.dispose();
    _examNotice.dispose();
    _heldNotice.dispose();
    _heldChanged.dispose();
    _rootBar.dispose();
    _examStateClient?.close();
    _syncController?.removeListener(_controller.reload);
    _controller.dispose();
    // Only dispose a controller this screen built itself; one forwarded
    // through widget.syncController is still owned by whichever screen
    // built it, and keeps running for that screen and any of its own
    // descendants.
    if (widget.syncController == null) _syncController?.dispose();
    super.dispose();
  }

  /// `_controller` is the one listenable `build()`'s `ListenableBuilder`
  /// ever subscribes to, so a sync controller discovered after the first
  /// frame (the paired root is only known once `_loadPairing` resolves)
  /// still needs a way to trigger a rebuild: every notification from
  /// [controller] is forwarded through `_controller.reload()`, which
  /// `ListenableBuilder` was already listening to from the start.
  void _attachSyncController(SyncController controller) {
    _syncController = controller;
    controller.addListener(_controller.reload);
  }

  /// Detaches [_syncController] from `_controller.reload`, disposes it
  /// (closing its port), and clears it and [_syncControllerKey]. Shared by
  /// a re-pair (before attaching the freshly built replacement) and an
  /// unpair (no replacement follows); both run only for the root screen
  /// that owns this controller.
  void _detachSyncController() {
    final stale = _syncController;
    if (stale != null) {
      stale.removeListener(_controller.reload);
      stale.dispose();
    }
    _syncController = null;
    _syncControllerKey = null;
  }

  void _openRequestedDeck() {
    if (_controller.isLoading) return;
    _controller.removeListener(_openRequestedDeck);
    for (final entry in _controller.entries) {
      if (entry.path != widget.openDeckPath) continue;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _openEntry(entry);
      });
      return;
    }
  }

  /// The remembered deck is offered only while its file exists and, for a
  /// paired one, while its desktop is the active one.
  void _refreshRootBar(Directory support, {required int pairings}) {
    if (!mounted || widget.dir != null || widget.masteredEntries != null) {
      return;
    }
    final last = LastDeck.load(support);
    final usable =
        last != null &&
        File(last.deckPath).existsSync() &&
        (!last.paired || last.root == _examRootDir);
    _rootBar.value = (otherDesktops: pairings > 1, last: usable ? last : null);
  }

  Future<void> _loadPairing() async {
    final support = await _support();
    _sittings = StartedSittings.load(support);
    final pairings = readPairings(support).length;
    _hasPairings = pairings > 0;
    final isPairedRootScreen =
        widget.dir == null && widget.masteredEntries == null;
    final config = readActivePairing(support);
    if (config == null) {
      _examRootDir = null;
      _refreshRootBar(support, pairings: pairings);
      if (isPairedRootScreen) {
        _pairedDir = null;
        _pairedLabel = null;
        _controller.setPairedRoot(null);
        _detachSyncController();
        if (mounted) _controller.reload();
      }
      if (mounted) _controller.setServerReachable(false);
      _stopExamPolling();
      return;
    }
    final String pairedDir;
    try {
      pairedDir = sync_bridge.pairedRootDirFor(
        support: support.path,
        rootId: config.rootId,
      );
    } on Object {
      _examRootDir = null;
      _refreshRootBar(support, pairings: pairings);
      if (isPairedRootScreen) {
        _pairedDir = null;
        _pairedLabel = null;
        _controller.setPairedRoot(null);
        _detachSyncController();
        if (mounted) _controller.reload();
      }
      if (mounted) _controller.setServerReachable(false);
      _stopExamPolling();
      return;
    }

    _examRootDir = pairedDir;
    _refreshRootBar(support, pairings: pairings);
    String? recoveryError;
    if (isPairedRootScreen) {
      try {
        sync_bridge.pairedRecoverFor(rootDir: pairedDir);
      } on Object catch (error) {
        recoveryError = 'could not prepare the paired folder: $error';
      }
      _pairedDir = pairedDir;
      _pairedLabel = pairingLabel(config, readPairingNames(support));
      _controller.setPairedRoot(pairedDir);
    }

    final syncControllerKey = (
      scheme: config.scheme,
      host: config.host,
      port: config.port,
      token: config.token,
      rootId: config.rootId,
    );
    final freshlyBuilt =
        isPairedRootScreen &&
        (_syncController == null || _syncControllerKey != syncControllerKey);
    if (freshlyBuilt) {
      _detachSyncController();
      final buildPort =
          widget.buildSyncPort ??
          (config, rootDir) =>
              sync_bridge.SyncBridgePort(config: config, rootDir: rootDir);
      _syncControllerKey = syncControllerKey;
      _attachSyncController(
        SyncController(
          port: buildPort(config, pairedDir),
          initialError: recoveryError,
        ),
      );
      if (mounted) _controller.reload();
    }

    final client = (widget.buildClient ?? HttpServerClient.new)(config);
    ServerVersion? probe;
    try {
      probe = await client.version();
    } on PairingExpired {
      probe = null;
    } finally {
      client.close();
    }
    final live =
        probe != null && compareVersions(probe.version, minServerVersion) >= 0;
    if (mounted) _controller.setServerReachable(live);
    _configureExamPolling(config, live: live);

    if (isPairedRootScreen) {
      final reported = probe?.rootId == config.rootId ? probe?.name : null;
      if (reported != null) {
        rememberPairingName(support, config.rootId, reported);
      }
      final label = pairingLabel(config, readPairingNames(support));
      if (_pairedLabel != label) {
        _pairedLabel = label;
        if (mounted) _controller.reload();
      }
    }

    if (freshlyBuilt && live && probe.rootId == config.rootId) {
      final syncController = _syncController!;
      unawaited(
        syncController.cycle().then((_) {
          if (mounted) _controller.reload();
        }),
      );
    }
  }

  void _stopExamPolling() {
    _examPollTimer?.cancel();
    _examPollTimer = null;
    _examStateClient?.close();
    _examStateClient = null;
    _examHandoff = null;
    _examClientKey = null;
    _remoteExam = null;
  }

  void _configureExamPolling(ServerConfig config, {required bool live}) {
    if (!mounted) return;
    final sittings = _sittings;
    if (!live || sittings == null) {
      _stopExamPolling();
      return;
    }
    final key = (
      scheme: config.scheme,
      host: config.host,
      port: config.port,
      token: config.token,
      rootId: config.rootId,
    );
    if (_examClientKey != key || _examStateClient == null) {
      _stopExamPolling();
      _examClientKey = key;
      final client = (widget.buildClient ?? HttpServerClient.new)(config);
      _examStateClient = client;
      _examHandoff = ExamHandoff(
        sittings: sittings,
        client: client,
        heldSitting: exam_bridge.heldExamSitting,
        receive: exam_bridge.heldExamReceive,
      );
    }
    _examPollTimer?.cancel();
    _examPollTimer = null;
    _examPollPaused = false;
    unawaited(_pollRemoteExam());
  }

  void _pauseExamPolling() {
    _examPollPaused = true;
    _examPollTimer?.cancel();
    _examPollTimer = null;
  }

  void _resumeExamPolling() {
    if (_examStateClient == null) return;
    _examPollPaused = false;
    unawaited(_pollRemoteExam());
  }

  void _keepPolling(RemoteExam? exam) {
    final record = _sittings?.bySitting(exam?.sitting);
    final owed =
        exam?.phase == 'generating' ||
        (exam?.phase == 'ready' && record != null && !record.fetched);
    if (!owed || _examPollPaused) {
      _examPollTimer?.cancel();
      _examPollTimer = null;
      return;
    }
    final interval = widget.generatePollInterval ?? const Duration(seconds: 5);
    _examPollTimer ??= Timer.periodic(interval, (_) => _pollRemoteExam());
  }

  String? _remoteExamKey(RemoteExam? exam) => exam == null
      ? null
      : '${exam.phase}\u0000${exam.sitting ?? ''}\u0000${exam.deck}'
            '\u0000${exam.estimate ?? ''}';

  Future<void> _pollRemoteExam() async {
    final client = _examStateClient;
    final handoff = _examHandoff;
    if (client == null || handoff == null || _examPollInFlight) return;
    _examPollInFlight = true;
    final epoch = _examSlotEpoch;
    RemoteExam? next;
    var handedOff = false;
    var expired = false;
    try {
      try {
        next = await client.examGet();
      } on PairingExpired {
        expired = true;
      } on Object {
        next = null;
      }
      final sitting = next?.sitting;
      if (!expired && next?.phase == 'ready' && sitting != null) {
        handedOff = true;
        try {
          await handoff.onReady(sitting);
        } on PairingExpired {
          expired = true;
        } on Object catch (_) {}
      }
    } finally {
      _examPollInFlight = false;
    }
    if (!mounted) return;
    if (handedOff) _afterHandoff();
    if (!identical(client, _examStateClient) || epoch != _examSlotEpoch) {
      return;
    }
    if (expired) {
      _controller.setServerReachable(false);
      _stopExamPolling();
      return;
    }
    if (next == null) {
      _keepPolling(_remoteExam);
      return;
    }
    final before = _remoteExamKey(_remoteExam);
    final after = _remoteExamKey(next);
    _remoteExam = next;
    _keepPolling(next);
    if (before != after) _controller.reload();
  }

  void _afterHandoff() {
    _heldChanged.value++;
    final sittings = _sittings;
    if (sittings == null) return;
    final unannounced = [
      for (final record in sittings.all)
        if (record.fetched && !record.announced) record,
    ];
    for (final record in unannounced) {
      record.announced = true;
      _snack('Exam ready: ${record.title}.');
    }
    final blocked = _blockedClaim;
    if (blocked != null && blocked.record.fetched) {
      _blockedClaim = null;
      if (_examNotice.value?.deck == blocked.deck) _examNotice.value = null;
    }
    if (unannounced.isEmpty) return;
    try {
      sittings.save();
    } on Object {
      return;
    }
  }

  void _syncAll() {
    _syncController?.cycle(everyListed: true);
  }

  void _pullAvailable(String name) {
    _syncController?.cycle(entry: name);
  }

  Future<void> _openSyncReport() async {
    final syncController = _syncController;
    if (syncController == null) return;
    final report = syncController.lastReport;
    final conflicts = syncController.pendingConflicts;
    final unpushedOrphans = syncController.unpushedEntries;
    await showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      builder: (_) => SyncReportSheet(
        report: report,
        conflicts: conflicts,
        unpushedOrphans: unpushedOrphans,
        onResolve: (deckId, keepPhone) =>
            syncController.resolve(deckId, keepPhone: keepPhone),
        onRemoveOrphan: syncController.removeOrphan,
      ),
    );
    syncController.markReportRead();
  }

  Future<void> _openConflictChoice(SyncPendingConflict conflict) async {
    final syncController = _syncController;
    if (syncController == null || !mounted) return;
    await showConflictChoiceSheet(
      context,
      conflict: conflict,
      onResolve: (deckId, keepPhone) =>
          syncController.resolve(deckId, keepPhone: keepPhone),
    );
  }

  Future<void> _rootSwitcherSheet() async {
    final support = await _support();
    if (!mounted) return;
    final pairings = readPairings(support);
    final active = readActivePairing(support);
    final chosen = await showRootSwitcherSheet(
      context,
      pairings: pairings,
      names: readPairingNames(support),
      activeRootId: active?.rootId,
    );
    if (chosen == null) return;
    await setActiveRoot(chosen.rootId, support: support);
    if (!mounted) return;
    // The phone's own root never changes on a switch: only which paired
    // desktop's entries the second section shows, resolved fresh by the
    // new screen's own _loadPairing.
    Navigator.of(context).pushReplacement(
      MaterialPageRoute(
        builder: (_) => PickerScreen(
          root: widget.root,
          device: widget.device,
          access: widget.access,
          currentThemeId: widget.currentThemeId,
          onSetTheme: widget.onSetTheme,
          supportDir: widget.supportDir,
          buildClient: widget.buildClient,
          generatePollInterval: widget.generatePollInterval,
          buildSyncPort: widget.buildSyncPort,
        ),
      ),
    );
  }

  void _openSettings() {
    Navigator.of(context).push(
      PageRouteBuilder<void>(
        transitionDuration: const Duration(milliseconds: 280),
        reverseTransitionDuration: const Duration(milliseconds: 240),
        pageBuilder: (_, _, _) => SettingsScreen(
          onSupport: _supportSheet,
          onConnectedDevices: _pairSheet,
          onTheme: _themeSheet,
          onAbout: _about,
          onTutorial: _openTutorial,
          onGenerate: _controller.serverReachable ? _generateSheet : null,
          onPairedDesktop: _hasPairings ? _rootSwitcherSheet : null,
        ),
        transitionsBuilder: (_, animation, _, child) {
          final curved = CurvedAnimation(
            parent: animation,
            curve: Curves.easeOutCubic,
            reverseCurve: Curves.easeInCubic,
          );
          return SlideTransition(
            position: Tween<Offset>(
              begin: const Offset(0, 1),
              end: Offset.zero,
            ).animate(curved),
            child: child,
          );
        },
      ),
    );
  }

  Future<void> _supportSheet() async {
    await showModalBottomSheet<void>(
      context: context,
      builder: (_) => const PickerSupportSheet(),
    );
  }

  Future<void> _openDeck(
    PickerEntry entry, {
    required String root,
    required bool isPaired,
    required PickerLaunch launch,
  }) async {
    await Navigator.of(context).push(
      MaterialPageRoute(
        builder: (_) => ReviewScreen(
          deckPath: entry.path,
          rootDir: root,
          depth: switch (launch.depth) {
            PickerDepth.recognize => ReviewDepth.recognize,
            PickerDepth.recall => ReviewDepth.recall,
            PickerDepth.reconstruct => ReviewDepth.reconstruct,
          },
          cram: launch.cram,
          skipIntroduction: launch.skipIntroduction,
          device: widget.device,
          supportDir: widget.supportDir,
          buildClient: widget.buildClient,
          syncController: isPaired ? _syncController : null,
        ),
      ),
    );
    _controller.reload();
  }

  Future<void> _openTraceSession(
    PickerEntry entry, {
    required String root,
    required bool isPaired,
  }) async {
    if (!mounted) return;
    await Navigator.of(context).push(
      MaterialPageRoute(
        builder: (_) => TraceSessionScreen(
          deckPath: entry.path,
          rootDir: root,
          device: widget.device,
          syncController: isPaired ? _syncController : null,
        ),
      ),
    );
    _controller.reload();
  }

  Future<void> _openWalk(
    PickerEntry entry, {
    required String root,
    bool cram = false,
  }) async {
    await Navigator.of(context).push(
      MaterialPageRoute(
        builder: (_) => WalkScreen(
          deckPath: entry.path,
          rootDir: root,
          cram: cram,
          device: widget.device,
          supportDir: widget.supportDir,
          buildClient: widget.buildClient,
        ),
      ),
    );
    _controller.reload();
  }

  void _pairingExpiredAtExam(String deckName) {
    _controller.setServerReachable(false);
    _stopExamPolling();
    _examNotice.value = (deck: deckName, text: 'pairing expired');
    _snack(pairingExpiredMessage);
  }

  Future<void> _startExamGeneration(
    PickerEntry entry, {
    required String root,
    required bool needsWorkOnly,
  }) async {
    if (_examStartInFlight) return;
    _examStartInFlight = true;
    try {
      await _startExamGenerationOnce(
        entry,
        root: root,
        needsWorkOnly: needsWorkOnly,
      );
    } finally {
      _examStartInFlight = false;
    }
  }

  Future<void> _startExamGenerationOnce(
    PickerEntry entry, {
    required String root,
    required bool needsWorkOnly,
  }) async {
    final client = _examStateClient;
    final handoff = _examHandoff;
    final sittings = _sittings;
    if (client == null || handoff == null || sittings == null) return;
    final deckName = examDeckName(deckPath: entry.path, rootDir: root);
    void notice(String text) =>
        _examNotice.value = (deck: deckName, text: text);
    _blockedClaim = null;
    final ExamSittingStart start;
    Map<String, dynamic>? ideas;
    try {
      start = exam_bridge.examSittingStart(
        deckPath: entry.path,
        rootDir: root,
        needsWorkOnly: needsWorkOnly,
        nowMs: BigInt.from(DateTime.now().millisecondsSinceEpoch),
      );
      final encoded = exam_bridge.examIdeasLoad(
        deckPath: entry.path,
        rootDir: root,
      );
      if (encoded != null) {
        ideas = Map<String, dynamic>.from(jsonDecode(encoded) as Map);
      }
    } on Object catch (error) {
      notice('could not prepare the exam: $error');
      return;
    }
    final Claim claim;
    try {
      claim = await handoff.claimBeforeStart();
    } on PairingExpired {
      if (!mounted) return;
      _afterHandoff();
      _pairingExpiredAtExam(deckName);
      return;
    } on Object {
      if (!mounted) return;
      _afterHandoff();
      notice('the desktop refused the exam');
      return;
    }
    if (!mounted) return;
    _afterHandoff();
    RemoteExam? started;
    try {
      switch (claim) {
        case ClaimBlocked(:final record):
          _blockedClaim = (
            deck: deckName,
            record: record,
            resume: () => _startExamGeneration(
              entry,
              root: root,
              needsWorkOnly: needsWorkOnly,
            ),
          );
          notice('could not fetch the exam for ${record.title}');
          return;
        case ClaimUnreachable():
          notice('the desktop refused the exam');
          return;
        case ClaimClear():
          if (_readHeld(root, start.deckId).held) return;
      }
      final failedSitting = _remoteExam?.error == null
          ? null
          : _remoteExam?.sitting;
      if (failedSitting != null && sittings.bySitting(failedSitting) != null) {
        await client.examClose(failedSitting);
      }
      started = await client.examStart(
        deckName,
        cards: start.cards,
        ideas: ideas,
      );
    } on PairingExpired {
      if (!mounted) return;
      _pairingExpiredAtExam(deckName);
      return;
    } on Object {
      started = null;
    }
    if (!mounted) return;
    final sitting = started?.sitting;
    if (started == null || sitting == null) {
      notice('the desktop refused the exam');
      return;
    }
    _examNotice.value = null;
    sittings.put(
      StartedSitting(
        root: root,
        deckPath: entry.path,
        title: entry.title,
        sitting: sitting,
        start: start,
      ),
    );
    _examSlotEpoch++;
    _remoteExam = started;
    _keepPolling(started);
  }

  Future<void> _cancelExamGeneration(
    BuildContext sheet,
    StartedSitting record,
    String deckName,
  ) async {
    final confirmed = await showDialog<bool>(
      context: sheet,
      builder: (dialog) => AlertDialog(
        title: const Text('Cancel preparation?'),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(dialog).pop(false),
            child: const Text('Keep'),
          ),
          TextButton(
            onPressed: () => Navigator.of(dialog).pop(true),
            child: const Text('Cancel preparation'),
          ),
        ],
      ),
    );
    final client = _examStateClient;
    if (confirmed != true || client == null) return;
    bool closed;
    try {
      closed = await client.examClose(record.sitting);
    } on Object {
      closed = false;
    }
    if (!closed) {
      if (!mounted) return;
      _examNotice.value = (
        deck: deckName,
        text: 'could not cancel the preparation',
      );
      return;
    }
    _examSlotEpoch++;
    _sittings?.remove(record.root, record.deckId);
    if (!mounted) return;
    _examNotice.value = null;
    _remoteExam = null;
    _keepPolling(null);
    _controller.reload();
  }

  Future<bool> _confirmDiscard(BuildContext context, String title) async =>
      await showDialog<bool>(
        context: context,
        builder: (dialog) => AlertDialog(
          title: const Text('Discard exam?'),
          content: Text(title),
          actions: [
            TextButton(
              onPressed: () => Navigator.of(dialog).pop(false),
              child: const Text('Keep'),
            ),
            TextButton(
              onPressed: () => Navigator.of(dialog).pop(true),
              child: const Text('Discard exam'),
            ),
          ],
        ),
      ) ==
      true;

  Future<bool> _discardHeld(
    BuildContext context, {
    required String root,
    required String deckId,
    required String title,
  }) async {
    if (!await _confirmDiscard(context, title)) return false;
    String? sitting;
    try {
      sitting = exam_bridge.heldExamSitting(root, deckId);
    } on Object {
      sitting = null;
    }
    final sittings = _sittings;
    final record = sittings?.bySitting(sitting);
    if (sittings != null && record != null) {
      record.fetched = true;
      record.announced = true;
      sittings.save();
    }
    exam_bridge.heldExamRemove(rootDir: root, deckId: deckId);
    _heldChanged.value++;
    final client = _examStateClient;
    if (sitting != null && client != null && root == _examRootDir) {
      unawaited(client.examClose(sitting).then<void>((_) {}, onError: (Object _) {}));
      unawaited(client.gradingClose(sitting).then<void>((_) {}, onError: (Object _) {}));
    }
    return true;
  }

  Future<void> _discardHeldFromSheet(
    BuildContext sheet,
    String deckName, {
    required String root,
    required String deckId,
    required String title,
  }) async {
    try {
      if (await _discardHeld(sheet, root: root, deckId: deckId, title: title)) {
        _heldNotice.value = null;
      }
    } on Object catch (error) {
      _heldNotice.value = (deck: deckName, text: bridgeErrorText(error));
    }
  }

  Future<bool> _discardReady(
    BuildContext sheet,
    String deckName,
    StartedSitting record, {
    required String title,
  }) async {
    final handoff = _examHandoff;
    if (handoff == null || !await _confirmDiscard(sheet, title)) {
      return false;
    }
    try {
      await handoff.discardReady(record);
    } on PairingExpired {
      if (!mounted) return false;
      _pairingExpiredAtExam(deckName);
      return false;
    } on Object catch (error) {
      if (!mounted) return false;
      _examNotice.value = (deck: deckName, text: bridgeErrorText(error));
      return false;
    }
    if (!mounted) return false;
    _heldChanged.value++;
    return true;
  }

  Future<void> _discardBlocked(BuildContext sheet) async {
    final blocked = _blockedClaim;
    if (blocked == null) return;
    if (await _discardReady(
      sheet,
      blocked.deck,
      blocked.record,
      title: blocked.record.title,
    )) {
      await blocked.resume();
    }
  }

  void _leaveHeldResult({required String root, required String deckId}) {
    try {
      final sittings = _sittings;
      final record = sittings?.bySitting(exam_bridge.heldExamSitting(root, deckId));
      if (sittings != null && record != null) {
        record.fetched = true;
        record.announced = true;
        sittings.save();
      }
      exam_bridge.heldExamRemove(rootDir: root, deckId: deckId);
    } on Object {
      return;
    }
  }

  Future<void> _openHeldExam(
    PickerEntry entry, {
    required String root,
    required String deckId,
  }) async {
    final support = await _support();
    if (!mounted) return;
    final config = readActivePairing(support);
    final client = config == null
        ? null
        : (widget.buildClient ?? HttpServerClient.new)(config);
    _pauseExamPolling();
    await Navigator.of(context).push(
      MaterialPageRoute(
        builder: (_) => ExamScreen(
          deckName: examDeckName(deckPath: entry.path, rootDir: root),
          held: exam_bridge.BridgeHeldExam(
            deckPath: entry.path,
            deckId: deckId,
            rootDir: root,
            device: widget.device,
          ),
          client: client,
          onLeaveResult: () => _leaveHeldResult(root: root, deckId: deckId),
          onDiscard: () => _discardHeld(
            context,
            root: root,
            deckId: deckId,
            title: entry.title,
          ),
        ),
      ),
    );
    if (!mounted) return;
    _resumeExamPolling();
    _controller.reload();
  }

  String? _examDeckId(String deckPath) {
    try {
      return exam_bridge.examDeckId(deckPath: deckPath);
    } on Object {
      return null;
    }
  }

  ({bool held, bool hasResult}) _readHeld(String root, String? deckId) {
    if (deckId == null) return (held: false, hasResult: false);
    try {
      final view = exam_bridge.heldExamView(rootDir: root, deckId: deckId);
      return (held: view != null, hasResult: view?.result != null);
    } on Object {
      return (held: true, hasResult: false);
    }
  }

  SyncPendingConflict? _pendingConflictFor(
    PickerEntry entry, {
    required String root,
    required bool isPaired,
  }) {
    final syncController = _syncController;
    if (!isPaired || syncController == null) return null;
    final deckId = deckIdForPath(
      entries: syncController.pairedEntries,
      rootDir: root,
      path: entry.path,
    );
    if (deckId == null) return null;
    for (final conflict in syncController.pendingConflicts) {
      if (conflict.deckId == deckId) return conflict;
    }
    return null;
  }

  Future<void> _openLaunchSheet(
    PickerEntry entry, {
    required String root,
    required bool isPaired,
  }) async {
    final conflict = _pendingConflictFor(entry, root: root, isPaired: isPaired);
    if (conflict != null) {
      await _openConflictChoice(conflict);
      return;
    }
    if (!mounted) return;
    bool? walkCram;
    var openHeld = false;
    final deckName = examDeckName(deckPath: entry.path, rootDir: root);
    _examNotice.value = null;
    _heldNotice.value = null;
    _blockedClaim = null;
    final deckId = _examDeckId(entry.path);
    final held = ValueNotifier(_readHeld(root, deckId));
    void readHeld() => held.value = _readHeld(root, deckId);
    _heldChanged.addListener(readHeld);
    final launch = await showModalBottomSheet<PickerLaunch>(
      context: context,
      isScrollControlled: true,
      builder: (sheet) => ListenableBuilder(
        listenable: Listenable.merge([
          _remoteExamSlot,
          _examNotice,
          _heldNotice,
          _heldChanged,
          held,
        ]),
        builder: (_, _) {
          final polled = _remoteExamSlot.value;
          final record = deckId == null
              ? null
              : _sittings?.forDeck(root, deckId);
          final (:action, :failure) = examActionFor(
            held: held.value.held,
            heldHasResult: held.value.hasResult,
            record: record,
            desk: polled.exam,
          );
          final holding =
              action == PickerExamAction.take ||
              action == PickerExamAction.result;
          final notice = holding ? _heldNotice.value : _examNotice.value;
          final blocked = _blockedClaim?.deck == deckName ? _blockedClaim : null;
          final elapsed = Duration(seconds: polled.exam?.elapsed ?? 0);
          return PickerDepthSheet(
            canRecognize: entry.canRecognize,
            onChoose: (launch) => Navigator.of(sheet).pop(launch),
            onWalk: (cram) {
              walkCram = cram;
              Navigator.of(sheet).pop();
            },
            exam: entry.examable || held.value.held
                ? PickerExamOffer(
                    locked: entry.locked,
                    serverLive: isPaired && _controller.serverReachable,
                    due: entry.examDue,
                    filterable: entry.examFilter != 'none',
                    action: action,
                    failure: failure,
                    notice: notice?.deck == deckName ? notice?.text : null,
                    preparingSince: action == PickerExamAction.preparing
                        ? polled.polledAt.subtract(elapsed)
                        : null,
                    onStart: (needsWorkOnly) {
                      if (holding) {
                        openHeld = true;
                        Navigator.of(sheet).pop();
                        return;
                      }
                      _startExamGeneration(
                        entry,
                        root: root,
                        needsWorkOnly: needsWorkOnly,
                      );
                    },
                    onCancel: action == PickerExamAction.preparing && record != null
                        ? () => _cancelExamGeneration(sheet, record, deckName)
                        : null,
                    onDiscard: holding && deckId != null
                        ? () => _discardHeldFromSheet(
                            sheet,
                            deckName,
                            root: root,
                            deckId: deckId,
                            title: entry.title,
                          )
                        : action == PickerExamAction.fetching && record != null
                        ? () => _discardReady(
                            sheet,
                            deckName,
                            record,
                            title: entry.title,
                          )
                        : blocked != null
                        ? () => _discardBlocked(sheet)
                        : null,
                  )
                : null,
          );
        },
      ),
    );
    _heldChanged.removeListener(readHeld);
    held.dispose();
    if (!mounted) return;
    final lateConflict = _pendingConflictFor(
      entry,
      root: root,
      isPaired: isPaired,
    );
    if (lateConflict != null) {
      await _openConflictChoice(lateConflict);
      return;
    }
    if (walkCram case final cram?) {
      unawaited(_rememberDeck(entry, root: root, isPaired: isPaired));
      await _openWalk(entry, root: root, cram: cram);
      return;
    }
    if (openHeld && deckId != null) {
      await _openHeldExam(entry, root: root, deckId: deckId);
      return;
    }
    if (launch == null) return;
    unawaited(_rememberDeck(entry, root: root, isPaired: isPaired));
    await _openDeck(entry, root: root, isPaired: isPaired, launch: launch);
  }

  Future<void> _rememberDeck(
    PickerEntry entry, {
    required String root,
    required bool isPaired,
  }) async {
    final last = LastDeck(
      root: root,
      dir: widget.dir,
      title: widget.title,
      deckPath: entry.path,
      paired: isPaired,
      workspaceSheet: widget.hasWorkspaceSheet,
    );
    try {
      last.save(await _support());
    } on Object {
      return;
    }
    if (!mounted || widget.dir != null || widget.masteredEntries != null) {
      return;
    }
    _rootBar.value = (otherDesktops: _rootBar.value.otherDesktops, last: last);
  }

  Future<void> _continueLastDeck() async {
    final last = _rootBar.value.last;
    if (last == null) return;
    final dir = last.dir;
    if (dir != null) {
      _pushPicker(
        root: last.root,
        dir: dir,
        title: last.title,
        isPaired: last.paired,
        hasWorkspaceSheet: last.workspaceSheet,
        openDeckPath: last.deckPath,
      );
      return;
    }
    PickerEntry? entry;
    for (final listed in [
      ..._controller.entries,
      ..._controller.pairedRootEntries,
    ]) {
      if (listed.path == last.deckPath) entry = listed;
    }
    if (entry == null) {
      try {
        for (final hit in await _port.listSearchable([last.root])) {
          if (hit.entry.path == last.deckPath) entry = hit.entry;
        }
      } on Object {
        return;
      }
    }
    if (entry == null || !mounted) return;
    _openEntryIn(entry, root: last.root, isPaired: last.paired);
  }

  String _ymd(DateTime value) =>
      '${value.year.toString().padLeft(4, '0')}'
      '-${value.month.toString().padLeft(2, '0')}'
      '-${value.day.toString().padLeft(2, '0')}';

  Future<void> _setDeadline(String dir, String? date) async {
    if (!widget.isPairedSubtree) {
      if (date == null) {
        _controller.clearDeadline(dir);
      } else {
        _controller.setDeadline(dir: dir, date: date);
      }
      return;
    }
    final support = await _support();
    if (!mounted) return;
    final config = readActivePairing(support);
    if (config == null) {
      _snack('Deadline not set: this phone is no longer paired.');
      return;
    }
    final name = dir
        .substring(widget.root.length)
        .replaceAll(Platform.pathSeparator, '/')
        .replaceFirst(RegExp('^/+'), '');
    final client = (widget.buildClient ?? HttpServerClient.new)(config);
    final DeadlineCall call;
    try {
      call = await _controller.setPairedDeadline(
        dir: dir,
        date: date,
        onDesktop: () => client.setWorkspaceDeadline(name, date),
      );
    } finally {
      client.close();
    }
    switch (call) {
      case DeadlineCall.saved:
        return;
      case DeadlineCall.unreachable:
        _snack(
          'Deadline not set: the desktop is unreachable, and a paired '
          'workspace takes its deadline from there.',
        );
      case DeadlineCall.refused:
        _snack('Deadline not set: the desktop refused it.');
      case DeadlineCall.expired:
        _snack('Deadline not set: pair this phone again first.');
    }
  }

  Future<void> _workspaceSheet() async {
    final dir = widget.dir;
    if (dir == null) return;
    final current = _controller.deadline;
    final action = await showModalBottomSheet<String>(
      context: context,
      builder: (sheet) => PickerWorkspaceSheet(
        current: current,
        onPick: () => Navigator.of(sheet).pop('pick'),
        onClear: () => Navigator.of(sheet).pop('clear'),
      ),
    );
    if (!mounted) return;
    if (action == 'clear') {
      await _setDeadline(dir, null);
      return;
    }
    if (action != 'pick') return;
    final today = DateTime.now();
    final currentDate = current == null
        ? null
        : DateTime.tryParse(current.date);
    final initial = (currentDate == null || currentDate.isBefore(today))
        ? today
        : currentDate;
    final picked = await showDatePicker(
      context: context,
      initialDate: initial,
      firstDate: today,
      lastDate: today.add(const Duration(days: 5 * 365)),
    );
    if (picked == null || !mounted) return;
    await _setDeadline(dir, _ymd(picked));
  }

  void _openEntry(PickerEntry entry) =>
      _openEntryIn(entry, root: widget.root, isPaired: widget.isPairedSubtree);

  void _openPairedEntry(PickerEntry entry) {
    final pairedDir = _pairedDir;
    if (pairedDir == null) return;
    _openEntryIn(entry, root: pairedDir, isPaired: true);
  }

  void _openSearchHit(PickerSearchHit hit) =>
      _openEntryIn(hit.entry, root: hit.root, isPaired: hit.root == _pairedDir);

  void _openEntryIn(
    PickerEntry entry, {
    required String root,
    required bool isPaired,
  }) {
    // A progress-error row is a diagnostic, not an action: the core refuses
    // the open, so navigating would only strand the user in a dead screen.
    if (entry.progressError && !entry.isWorkspace) return;
    if (entry.isWorkspace) {
      _drillInto(entry, root: root, isPaired: isPaired);
    } else if (entry.isTrace) {
      final conflict = _pendingConflictFor(
        entry,
        root: root,
        isPaired: isPaired,
      );
      if (conflict != null) {
        _openConflictChoice(conflict);
      } else {
        _openTraceSession(entry, root: root, isPaired: isPaired);
      }
    } else {
      _openLaunchSheet(entry, root: root, isPaired: isPaired);
    }
  }

  void _drillInto(
    PickerEntry entry, {
    required String root,
    required bool isPaired,
  }) {
    final below = entry.path.startsWith(root)
        ? entry.path
              .substring(root.length)
              .replaceFirst(RegExp('^[/\\\\]+'), '')
        : entry.path;
    final topLevel = !below.contains(RegExp('[/\\\\]'));
    _pushPicker(
      root: root,
      dir: entry.path,
      title: entry.title,
      isPaired: isPaired,
      hasWorkspaceSheet: entry.canSetDeadline && (!isPaired || topLevel),
    );
  }

  void _pushPicker({
    required String root,
    required String dir,
    required String? title,
    required bool isPaired,
    required bool hasWorkspaceSheet,
    String? openDeckPath,
  }) {
    _pauseExamPolling();
    unawaited(
      Navigator.of(context)
          .push(
            MaterialPageRoute(
              builder: (_) => PickerScreen(
                root: root,
                dir: dir,
                title: title,
                device: widget.device,
                supportDir: widget.supportDir,
                buildClient: widget.buildClient,
                generatePollInterval: widget.generatePollInterval,
                syncController: _syncController,
                isPairedSubtree: isPaired,
                isPushedRoute: true,
                hasWorkspaceSheet: hasWorkspaceSheet,
                openDeckPath: openDeckPath,
              ),
            ),
          )
          .then((_) {
            if (mounted) unawaited(_loadPairing());
          }),
    );
  }

  void _openMastered(List<PickerEntry> mastered) {
    _pauseExamPolling();
    unawaited(
      Navigator.of(context)
          .push(
            MaterialPageRoute(
              builder: (_) => PickerScreen.mastered(
                root: widget.root,
                entries: mastered,
                device: widget.device,
                syncController: _syncController,
              ),
            ),
          )
          .then((_) {
            if (mounted) unawaited(_loadPairing());
          }),
    );
  }

  Future<void> _openTutorial() async {
    final Directory support;
    try {
      support = await _support();
    } catch (_) {
      _snack('could not open the tutorial.');
      return;
    }
    if (!mounted) return;
    await Navigator.of(context).push(
      MaterialPageRoute(
        builder: (_) => WalkScreen.tutorial(
          baseDir: '${support.path}/tutorial',
          device: widget.device,
          supportDir: widget.supportDir,
          buildClient: widget.buildClient,
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: Listenable.merge([_controller, _rootBar]),
      builder: (context, _) {
        // Read fresh on every rebuild (not snapshotted above): this
        // callback re-runs on a plain _controller.reload() forwarded
        // from _syncController, so a stale local would still show the
        // pre-cycle state.
        final syncController = _syncController;
        final isPairedRootScreen =
            widget.dir == null && widget.masteredEntries == null;
        return PickerView(
          entries: _controller.entries,
          isLoading: _controller.isLoading,
          deadline: _controller.deadline,
          isRoot: widget.dir == null,
          isMasteredView: _controller.isMasteredView,
          leading: widget.isPushedRoute
              ? const BackButton()
              : widget.dir == null && widget.onSetTheme != null
              ? IconButton(
                  icon: const Icon(Icons.menu),
                  tooltip: 'Settings',
                  onPressed: _openSettings,
                )
              : const SizedBox(width: 56),
          title: widget.title,
          onOpenEntry: _openEntry,
          onOpenMastered: _openMastered,
          onAddTutorial: _openTutorial,
          syncStatus: syncController?.statusLine,
          onOpenSyncReport: syncController == null ? null : _openSyncReport,
          pairedLabel: isPairedRootScreen ? _pairedLabel : null,
          pairedEntries: isPairedRootScreen
              ? _controller.pairedRootEntries
              : const [],
          onOpenPairedEntry: isPairedRootScreen ? _openPairedEntry : null,
          onSyncAll: syncController != null && isPairedRootScreen
              ? _syncAll
              : null,
          syncBusy: syncController?.running ?? false,
          availableEntries: syncController != null && isPairedRootScreen
              ? syncController.availableEntries
              : const [],
          onPullAvailable: syncController != null && isPairedRootScreen
              ? _pullAvailable
              : null,
          stripFor: _controller.stripFor,
          onOpenSearch: isPairedRootScreen ? _controller.openSearch : null,
          searchOpen: _controller.searchOpen,
          isSearching: _controller.isSearching,
          searchHits: _controller.searchHits,
          onQueryChanged: _controller.setQuery,
          onCloseSearch: _controller.closeSearch,
          onOpenSearchHit: _openSearchHit,
          onSwitchDesktop: isPairedRootScreen && _rootBar.value.otherDesktops
              ? _rootSwitcherSheet
              : null,
          onContinue: isPairedRootScreen && _rootBar.value.last != null
              ? _continueLastDeck
              : null,
          onWorkspaceSheet: widget.hasWorkspaceSheet ? _workspaceSheet : null,
        );
      },
    );
  }

  Future<void> _themeSheet() async {
    final onSetTheme = widget.onSetTheme;
    if (onSetTheme == null) return;
    final current = widget.currentThemeId ?? alixThemes.first.id;
    await showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      builder: (sheet) => PickerThemeSheet(
        current: current,
        onChoose: (theme) {
          onSetTheme(theme);
          Navigator.of(sheet).pop();
        },
      ),
    );
  }

  Future<Directory> _support() async =>
      widget.supportDir ?? await getApplicationSupportDirectory();

  Future<void> _pairSheet() async {
    final support = await _support();
    if (!mounted) return;
    final message = await showPairingSheet(
      context,
      support: support,
      buildClient: widget.buildClient ?? HttpServerClient.new,
    );
    if (!mounted) return;
    if (message != null) _snack(message);
    unawaited(_loadPairing());
  }

  Future<void> _generateSheet() async {
    final support = await _support();
    if (!mounted) return;
    final config = readActivePairing(support);
    if (config == null) return;
    final client = (widget.buildClient ?? HttpServerClient.new)(config);
    final controller = GenerateController(
      client: client,
      pollInterval:
          widget.generatePollInterval ?? const Duration(milliseconds: 400),
    );

    final dto = await showModalBottomSheet<RemoteGenerate>(
      context: context,
      isScrollControlled: true,
      builder: (_) => GenerateSheet(controller: controller),
    );

    final deck = dto?.deck;
    final filename = dto?.filename;
    if (deck == null || filename == null) return;

    if (!mounted) {
      await client.generateClose().catchError((_) {});
      client.close();
      return;
    }

    final dest = await Navigator.of(context).push<String>(
      MaterialPageRoute(builder: (_) => FolderBrowser(start: widget.root)),
    );
    if (dest == null) {
      await client.generateClose().catchError((_) {});
      client.close();
      _snack('alix did not save the generated deck.');
      return;
    }

    final written = _port.applyGeneratedDeck(
      decksDir: dest,
      filename: filename,
      text: deck,
    );
    await client.generateClose().catchError((_) {});
    client.close();
    if (!mounted) return;
    _snack('saved as $written');
    _controller.reload();
  }

  void _snack(String text) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(text)));
  }

  Future<void> _about() async {
    final app = await widget.access?.appVersion();
    if (!mounted) return;
    showAboutDialog(
      context: context,
      applicationName: 'Alix',
      applicationVersion: aboutVersion(app: app, core: _port.coreVersion),
      applicationIcon: Image.asset(
        'assets/icon/alix-192.png',
        width: 48,
        height: 48,
      ),
      applicationLegalese: 'MIT or Apache-2.0, at your option.',
    );
  }
}

import 'dart:io';

import 'package:flutter/material.dart';
import 'package:path_provider/path_provider.dart';

import 'package:alix_mobile/bootstrap.dart';
import 'package:alix_mobile/bridge/walk_bridge.dart';
import 'package:alix_mobile/pairing_sheet.dart';
import 'package:alix_mobile/review/notes_sheet.dart';
import 'package:alix_mobile/review/review_card.dart'
    show
        ReviewAnswerSheetView,
        ReviewHelpMode,
        showHideSheet,
        showReviewHelpSheet;
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/review_view.dart' show ReviewCantOpenView;
import 'package:alix_mobile/review/sheet_guard.dart';
import 'package:alix_mobile/server_client.dart';
import 'package:alix_mobile/tutor_conversation.dart';
import 'package:alix_mobile/tutor_sheet.dart';
import 'package:alix_mobile/walk/walk_controller.dart';
import 'package:alix_mobile/walk/walk_port.dart';
import 'package:alix_mobile/walk/walk_view.dart';

class WalkScreen extends StatefulWidget {
  const WalkScreen({
    super.key,
    required String this.deckPath,
    required String this.rootDir,
    this.device,
    this.supportDir,
    this.buildClient,
    this.factory = const WalkBridgeFactory(),
    this.cram = false,
  }) : tutorialBase = null;

  const WalkScreen.tutorial({
    super.key,
    required String baseDir,
    this.device,
    this.supportDir,
    this.buildClient,
    this.factory = const WalkBridgeFactory(),
  }) : tutorialBase = baseDir,
       deckPath = null,
       rootDir = null,
       cram = false;

  final String? deckPath;
  final String? rootDir;
  final String? tutorialBase;
  final String? device;
  final Directory? supportDir;
  final ServerClient Function(ServerConfig)? buildClient;
  final WalkPortFactory factory;
  final bool cram;

  @override
  State<WalkScreen> createState() => _WalkScreenState();
}

class _WalkScreenState extends State<WalkScreen> {
  late final WalkController _controller;
  final TextEditingController _attempt = TextEditingController();

  ServerClient? _client;
  String? _autoOpenedTopic;
  final _sheets = SheetGuard();
  final _answerKey = GlobalKey();
  ReviewBarOffers _offers = ReviewBarOffers();

  TutorConversation? _tutor;
  final List<TutorConversation> _retiredTutors = [];
  final _tutorSlot = TutorSlot();
  bool _tutorSheetOpen = false;

  @override
  void initState() {
    super.initState();
    final base = widget.tutorialBase;
    _controller = base != null
        ? WalkController.tutorial(
            factory: widget.factory,
            baseDir: base,
            device: widget.device,
          )
        : WalkController(
            factory: widget.factory,
            deckPath: widget.deckPath!,
            rootDir: widget.rootDir!,
            device: widget.device,
            cram: widget.cram,
          );
    if (_controller.openError == null) {
      _offers = _controller.offers;
      _probeServer();
    }
  }

  @override
  void dispose() {
    _attempt.dispose();
    _controller.dispose();
    _tutor?.dispose();
    for (final retired in _retiredTutors) {
      retired.dispose();
    }
    _tutorSlot.dispose();
    _client?.close();
    super.dispose();
  }

  Future<void> _probeServer() async {
    final support = widget.supportDir ?? await getApplicationSupportDirectory();
    final config = readActivePairing(support);
    if (config == null) return;
    final client = (widget.buildClient ?? HttpServerClient.new)(config);
    ServerVersion? probe;
    try {
      probe = await client.version();
    } on PairingExpired {
      client.close();
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: const Text(
            'Pairing expired. Pair again from Settings → Connected devices.',
          ),
          action: SnackBarAction(
            label: 'Re-pair',
            onPressed: () {
              if (!mounted) return;
              showPairingSheet(
                context,
                support: support,
                buildClient: widget.buildClient ?? HttpServerClient.new,
              );
            },
          ),
        ),
      );
      return;
    }
    final live =
        probe != null && compareVersions(probe.version, minServerVersion) >= 0;
    if (!live || !mounted) {
      client.close();
      return;
    }
    _client = client;
    _controller.setServerLive(true);
  }

  void _openTutor(ReviewTutorCardModel tutor) {
    final client = _client;
    if (client == null) return;
    final conversation = _tutorFor(tutor, client);
    _tutorSheetOpen = true;
    showTutorSheet(
      context,
      conversation,
      frontRuns: _controller.state.card?.frontRuns,
    ).whenComplete(() => _tutorSheetOpen = false);
  }

  TutorConversation _tutorFor(ReviewTutorCardModel tutor, ServerClient client) {
    final current = _tutor;
    if (current != null && current.card.cardId == tutor.id) return current;
    if (current != null) _retireTutor(current);
    return _tutor = TutorConversation(
      card: TutorCardContext(
        deckId: tutor.deckId,
        cardId: tutor.id,
        subject: tutor.subject,
        front: tutor.front,
        back: tutor.back,
        at: tutor.at,
      ),
      client: client,
      slot: _tutorSlot,
      mint: (front, back) async =>
          _controller.mintTutorCard(front: front, back: back),
      record: (block) async => _controller.recordMintedCard(block: block),
      onNote: (notes) => _controller.applyCardNote(id: tutor.id, notes: notes),
      onMessage: _tutorMessage,
      personalWrites: !_controller.isTutorial,
    );
  }

  void _tutorMessage(String text) {
    if (_tutorSheetOpen || !mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(text)));
  }

  void _retireTutor(TutorConversation conversation) {
    _retiredTutors.add(conversation);
    conversation.retire(onDisposed: () => _retiredTutors.remove(conversation));
  }

  void _showHelp(
    ReviewCardModel card,
    ReviewHelpMode initialMode, {
    bool answered = false,
  }) {
    if (!mounted) return;
    _sheets.show(
      () => showReviewHelpSheet(
        context,
        card,
        initialMode: initialMode,
        offerHints: !answered,
        openedHints: () => _controller.openedHints,
        onOpenHint: _controller.openHint,
        onNextHint: _controller.openNextHint,
      ),
    );
  }

  void _openTopic(ReviewCardModel card) {
    _showHelp(card, ReviewHelpMode.topic);
  }

  void _openTopicAnswered(ReviewCardModel card) {
    _showHelp(card, ReviewHelpMode.topic, answered: true);
  }

  void _openHint(ReviewCardModel card) {
    if (!_controller.openHint()) return;
    _showHelp(card, ReviewHelpMode.hint);
  }

  void _openNotes(ReviewCardModel card) {
    if (!mounted) return;
    _sheets.show(() => showNotesSheet(context, card));
  }

  void _openAnswerSheet(ReviewCardModel card, ReviewAnswerSheetView view) {
    final answer = _answerKey.currentContext;
    if (answer == null) return;
    _sheets.show(
      () => showHideSheet(
        answer,
        citations: card.citations,
        view: view,
      ),
    );
  }

  void _closeSheet() {
    if (mounted) _sheets.close(context);
  }

  void _skip() {
    _closeSheet();
    _controller.skip();
  }

  void _reveal() {
    _closeSheet();
    _controller.reveal();
  }

  void _revealNextLine() {
    final card = _controller.state.card;
    if (card != null &&
        _controller.revealedLines + 1 >= revealStepCount(card)) {
      _closeSheet();
    }
    _controller.revealNextLine();
  }

  void _choose(int chosen) {
    _closeSheet();
    _controller.choose(chosen);
  }

  void _submitChoices() {
    _closeSheet();
    _controller.submitChoices();
  }

  void _grade(ReviewGrade grade) {
    _closeSheet();
    _controller.grade(grade);
  }

  void _autoOpenTopic(bool topicFirst, ReviewCardModel? card) {
    if (card == null || !topicFirst || !card.hasTopic) return;
    final key = card.topic.join('\n');
    if (_autoOpenedTopic == key) return;
    _autoOpenedTopic = key;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _openTopic(card);
    });
  }

  void _nextWalk() {
    _autoOpenedTopic = null;
    _controller.nextWalk();
    _offers = _controller.offers;
  }

  @override
  Widget build(BuildContext context) {
    if (_controller.openError case final error?) {
      return ReviewCantOpenView(message: error);
    }
    return ListenableBuilder(
      listenable: _controller,
      builder: (context, _) {
        final state = _controller.state;
        final card = state.card;
        if (card != null) _offers.absorb(card);
        _autoOpenTopic(state.topicFirst, card);
        return WalkView(
          state: state,
          served: _controller.served,
          hintOpened: _controller.openedHints > 0,
          choice: _controller.choice,
          multiChoice: _controller.multiChoice,
          multiSelected: _controller.multiSelected,
          sketch: _controller.sketch,
          onSketchBegin: _controller.sketchBegin,
          onSketchExtend: _controller.sketchExtend,
          onSketchEnd: _controller.sketchEnd,
          onSketchTool: _controller.selectSketchTool,
          onSketchUndo: _controller.sketchUndo,
          onSketchClear: _controller.sketchClear,
          attemptController: _attempt,
          typedControllers: const [],
          serverLive: _controller.serverLive,
          tutorCard: state.card == null ? null : _controller.tutorCard,
          onChoose: _choose,
          onToggleChoice: _controller.toggleChoice,
          onSubmitChoices: _submitChoices,
          onReveal: _reveal,
          revealedLines: _controller.revealedLines,
          onRevealNextLine: _revealNextLine,
          onGrade: _grade,
          onOpenHint: _openHint,
          onNextWalk: _nextWalk,
          onOpenTutor: _openTutor,
          onOpenTopic: _openTopic,
          onOpenTopicAnswered: _openTopicAnswered,
          onSkip: _controller.canSkip ? _skip : null,
          onOpenSource: (card) =>
              _openAnswerSheet(card, ReviewAnswerSheetView.source),
          onHide: (card) => _openAnswerSheet(card, ReviewAnswerSheetView.hide),
          onOpenNotes: _openNotes,
          barOffers: _offers,
          answerKey: _answerKey,
        );
      },
    );
  }
}

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';

import 'package:alix_mobile/leave_guard.dart';
import 'package:alix_mobile/review/crumb_strip.dart';
import 'package:alix_mobile/review/review_card.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/review/sketch.dart';
import 'package:alix_mobile/review/review_summary.dart';
import 'package:alix_mobile/theme.dart';

const _mono = 'IBM Plex Mono';

class ReviewCantOpenView extends StatelessWidget {
  const ReviewCantOpenView({super.key, required this.message});

  final String message;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final tokens = theme.alix;
    return Scaffold(
      appBar: alixAppBar(context),
      body: Center(
        child: Padding(
          padding: const EdgeInsets.all(32),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                'CAN\'T OPEN THIS DECK',
                style: TextStyle(
                  fontFamily: _mono,
                  fontSize: 12,
                  letterSpacing: 2,
                  color: tokens.faint,
                ),
              ),
              const SizedBox(height: 16),
              Text(
                message,
                textAlign: TextAlign.center,
                style: theme.textTheme.bodyMedium?.copyWith(color: tokens.dim),
              ),
              const SizedBox(height: 24),
              FilledButton(
                onPressed: () => Navigator.of(context).maybePop(),
                child: const Text('Back'),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class ReviewView extends StatelessWidget {
  const ReviewView({
    super.key,
    required this.state,
    required this.served,
    this.hintOpened = false,
    required this.crumb,
    required this.revealed,
    required this.revealedLines,
    required this.choice,
    required this.multiChoice,
    required this.multiSelected,
    required this.checkFeedback,
    required this.typelineChecked,
    required this.tickedKeypoints,
    required this.sketch,
    required this.onSketchBegin,
    required this.onSketchExtend,
    required this.onSketchEnd,
    required this.onSketchTool,
    required this.onSketchUndo,
    required this.onSketchClear,
    required this.attemptOpen,
    required this.attemptController,
    required this.typedControllers,
    required this.serverLive,
    required this.tutorCard,
    required this.verdictGrade,
    required this.cram,
    required this.nowMs,
    required this.confirmLeave,
    required this.onChoose,
    required this.onToggleChoice,
    required this.onSubmitChoices,
    required this.onCheck,
    required this.onOpenAttempt,
    required this.onToggleKeypoint,
    required this.onReveal,
    required this.onRevealNextLine,
    required this.onIntroduce,
    required this.onGrade,
    required this.onOpenTutor,
    required this.onOpenTopic,
    required this.onOpenHint,
    required this.onRestart,
    required this.onSkip,
    required this.onOpenTopicAnswered,
    required this.onOpenSource,
    required this.onHide,
    required this.onOpenNotes,
    required this.barOffers,
    this.onTopicRead,
    required this.answerKey,
  });

  final ReviewStateModel state;
  final int served;
  final bool hintOpened;
  final ReviewCrumbModel? crumb;
  final bool revealed;
  final int revealedLines;
  final ReviewChoiceFeedbackModel? choice;
  final ReviewMultiChoiceFeedbackModel? multiChoice;
  final Set<int> multiSelected;
  final ReviewCheckFeedbackModel? checkFeedback;
  final List<ReviewTypedResultModel> typelineChecked;
  final Set<int> tickedKeypoints;
  final Sketch sketch;
  final void Function(Offset point, PointerDeviceKind kind) onSketchBegin;
  final ValueChanged<Offset> onSketchExtend;
  final VoidCallback onSketchEnd;
  final ValueChanged<SketchTool> onSketchTool;
  final VoidCallback onSketchUndo;
  final VoidCallback onSketchClear;
  final bool attemptOpen;
  final TextEditingController attemptController;
  final List<TextEditingController> typedControllers;
  final bool serverLive;
  final ReviewTutorCardModel? tutorCard;
  final ReviewGrade verdictGrade;
  final bool cram;
  final int nowMs;
  final Future<bool> Function(BuildContext context) confirmLeave;
  final ValueChanged<int> onChoose;
  final ValueChanged<int> onToggleChoice;
  final VoidCallback onSubmitChoices;
  final ValueChanged<List<String>> onCheck;
  final VoidCallback onOpenAttempt;
  final ValueChanged<int> onToggleKeypoint;
  final VoidCallback onReveal;
  final VoidCallback onRevealNextLine;
  final VoidCallback onIntroduce;
  final ValueChanged<ReviewGrade> onGrade;
  final ValueChanged<ReviewTutorCardModel> onOpenTutor;
  final ValueChanged<ReviewCardModel> onOpenTopic;
  final ValueChanged<ReviewCardModel> onOpenHint;
  final VoidCallback onRestart;
  final VoidCallback onSkip;
  final ValueChanged<ReviewCardModel> onOpenTopicAnswered;
  final ValueChanged<ReviewCardModel> onOpenSource;
  final ValueChanged<ReviewCardModel> onHide;
  final ValueChanged<ReviewCardModel> onOpenNotes;
  final ReviewBarOffers barOffers;
  final VoidCallback? onTopicRead;
  final GlobalKey answerKey;

  @override
  Widget build(BuildContext context) {
    final card = state.card;
    final cardView = card == null
        ? null
        : ReviewCardView(
            state: state,
            served: served,
            hintOpened: hintOpened,
            revealed: revealed,
            revealedLines: revealedLines,
            choice: choice,
            multiChoice: multiChoice,
            multiSelected: multiSelected,
            checkFeedback: checkFeedback,
            typelineChecked: typelineChecked,
            tickedKeypoints: tickedKeypoints,
            sketch: sketch,
            onSketchBegin: onSketchBegin,
            onSketchExtend: onSketchExtend,
            onSketchEnd: onSketchEnd,
            onSketchTool: onSketchTool,
            onSketchUndo: onSketchUndo,
            onSketchClear: onSketchClear,
            attemptOpen: attemptOpen,
            attemptController: attemptController,
            typedControllers: typedControllers,
            serverLive: serverLive,
            tutorCard: tutorCard,
            verdictGrade: verdictGrade,
            onChoose: onChoose,
            onToggleChoice: onToggleChoice,
            onSubmitChoices: onSubmitChoices,
            onCheck: onCheck,
            onOpenAttempt: onOpenAttempt,
            onToggleKeypoint: onToggleKeypoint,
            onReveal: onReveal,
            onRevealNextLine: onRevealNextLine,
            onIntroduce: onIntroduce,
            onGrade: onGrade,
            onOpenTutor: onOpenTutor,
            onOpenTopic: onOpenTopic,
            onOpenHint: onOpenHint,
            onSkip: onSkip,
            onOpenTopicAnswered: onOpenTopicAnswered,
            onOpenSource: onOpenSource,
            onHide: onHide,
            onOpenNotes: onOpenNotes,
            barOffers: barOffers,
            onTopicRead: onTopicRead,
            answerKey: answerKey,
            keyboardOpen: MediaQuery.viewInsetsOf(context).bottom > 0,
          );
    return LeaveGuard(
      finished: state.finished,
      confirm: () => confirmLeave(context),
      child: Scaffold(
        appBar: alixAppBar(
          context,
          title: Padding(
            padding: const EdgeInsets.only(right: 12),
            child: Text(
              state.label,
              key: const ValueKey('review-title'),
              maxLines: 1,
              softWrap: false,
              overflow: TextOverflow.ellipsis,
            ),
          ),
          actions: [
            if (!state.finished) AppBarCount('${state.remaining} left'),
          ],
        ),
        body: SafeArea(
          child: Column(
            children: [
              if (crumb == null || crumb!.regions.isEmpty)
                const SizedBox.shrink()
              else
                CrumbStrip(crumb: crumb!),
              if (state.saveError case final saveError?)
                _SaveBanner(saveError: saveError),
              Expanded(
                child: card == null
                    ? ReviewSummaryView(
                        state: state,
                        nowMs: nowMs,
                        cram: cram,
                        onRestart: onRestart,
                      )
                    : cardView!,
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _SaveBanner extends StatelessWidget {
  const _SaveBanner({required this.saveError});

  final String saveError;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Container(
      margin: const EdgeInsets.fromLTRB(12, 8, 12, 0),
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
      decoration: BoxDecoration(
        color: theme.colorScheme.errorContainer,
        borderRadius: BorderRadius.circular(8),
      ),
      child: Tooltip(
        message: saveError,
        child: Text(
          "Progress isn't being saved. Grades stay on screen and save with "
          'the next successful one.',
          style: theme.textTheme.bodySmall?.copyWith(
            color: theme.colorScheme.onErrorContainer,
          ),
        ),
      ),
    );
  }
}

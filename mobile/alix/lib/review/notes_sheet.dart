import 'package:flutter/material.dart';

import 'package:alix_mobile/review/review_card.dart';
import 'package:alix_mobile/review/review_models.dart';
import 'package:alix_mobile/theme.dart';

Future<void> showNotesSheet(BuildContext context, ReviewCardModel card) {
  return showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    builder: (_) => NotesSheet(notes: card.note),
  );
}

IconData noteBadgeGlyph(ReviewBadge badge) => switch (badge) {
  ReviewBadge.note => Icons.info_outline,
  ReviewBadge.tip => Icons.lightbulb_outline,
  ReviewBadge.important => Icons.feedback_outlined,
  ReviewBadge.warning => Icons.warning_amber_outlined,
  ReviewBadge.caution => Icons.report_outlined,
};

String noteBadgeTitle(ReviewBadge badge) => switch (badge) {
  ReviewBadge.note => 'Note',
  ReviewBadge.tip => 'Tip',
  ReviewBadge.important => 'Important',
  ReviewBadge.warning => 'Warning',
  ReviewBadge.caution => 'Caution',
};

/// One note of a card at a time, with one tab per note below it when there
/// are several.
class NotesSheet extends StatefulWidget {
  const NotesSheet({super.key, required this.notes});

  final List<ReviewNoteModel> notes;

  @override
  State<NotesSheet> createState() => _NotesSheetState();
}

class _NotesSheetState extends State<NotesSheet> {
  int _selected = 0;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final tokens = theme.alix;
    final notes = widget.notes;
    final shown = notes.isEmpty ? null : notes[_selected];
    final kind = shown == null ? 'Notes' : noteBadgeTitle(shown.badge);
    return SafeArea(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(8, 8, 8, 20),
        child: Column(
          key: const ValueKey('notes-sheet'),
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(12, 12, 12, 14),
              child: Text(
                kind,
                key: const ValueKey('notes-sheet-title'),
                semanticsLabel: shown == null ? null : 'Notes: $kind',
                style: theme.textTheme.titleMedium?.copyWith(
                  color: shown == null
                      ? null
                      : badgeColour(shown.badge, theme.brightness),
                ),
              ),
            ),
            Flexible(
              child: ScrollWithMoreHint(
                key: ValueKey(_selected),
                child: SingleChildScrollView(
                  key: const ValueKey('notes-sheet-list'),
                  primary: true,
                  padding: const EdgeInsets.symmetric(horizontal: 12),
                  child: shown == null ? null : reviewNoteBody(shown, tokens),
                ),
              ),
            ),
            if (notes.length > 1)
              Padding(
                padding: const EdgeInsets.fromLTRB(12, 14, 12, 0),
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    border: Border(top: BorderSide(color: tokens.line)),
                  ),
                  child: Row(
                    key: const ValueKey('notes-sheet-tabs'),
                    children: [
                      for (final (index, note) in notes.indexed)
                        _NoteTab(
                          key: ValueKey('notes-tab-$index'),
                          badge: note.badge,
                          underlined: index == _selected,
                          onTap: () => setState(() => _selected = index),
                        ),
                    ],
                  ),
                ),
              ),
            SizedBox(
              height: 48,
              child: TextButton(
                key: const ValueKey('notes-sheet-close'),
                onPressed: () => Navigator.of(context).pop(),
                style: TextButton.styleFrom(foregroundColor: tokens.dim),
                child: const Text('Close'),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _NoteTab extends StatelessWidget {
  const _NoteTab({
    super.key,
    required this.badge,
    required this.underlined,
    required this.onTap,
  });

  final ReviewBadge badge;
  final bool underlined;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colour = badgeColour(badge, Theme.of(context).brightness);
    return Semantics(
      button: true,
      selected: underlined,
      label: badge.name,
      child: InkWell(
        onTap: onTap,
        child: Container(
          width: 44,
          height: 40,
          margin: const EdgeInsets.only(right: 4),
          decoration: BoxDecoration(
            border: Border(
              bottom: BorderSide(
                color: underlined ? colour : Colors.transparent,
                width: 2,
              ),
            ),
          ),
          child: Icon(
            noteBadgeGlyph(badge),
            size: 20,
            color: underlined ? colour : colour.withValues(alpha: 0.6),
          ),
        ),
      ),
    );
  }
}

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

/// Every note of a card in one scrolling list, with one tab per note pinned
/// above it when there are several.
class NotesSheet extends StatefulWidget {
  const NotesSheet({super.key, required this.notes});

  final List<ReviewNoteModel> notes;

  @override
  State<NotesSheet> createState() => _NotesSheetState();
}

class _NotesSheetState extends State<NotesSheet> {
  final _scroll = ScrollController();
  final _listKey = GlobalKey();
  late final List<GlobalKey> _noteKeys = [
    for (final _ in widget.notes) GlobalKey(),
  ];
  int? _tapped;

  @override
  void initState() {
    super.initState();
    _scroll.addListener(_onScroll);
  }

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  void _onScroll() => setState(() {});

  double? _noteTop(int index) {
    final list = _listKey.currentContext?.findRenderObject() as RenderBox?;
    final note =
        _noteKeys[index].currentContext?.findRenderObject() as RenderBox?;
    if (list == null || note == null) return null;
    return note.localToGlobal(Offset.zero, ancestor: list).dy;
  }

  int get _underlined {
    final tapped = _tapped;
    if (tapped != null) return tapped;
    if (!_scroll.hasClients) return 0;
    final position = _scroll.position;
    if (position.maxScrollExtent <= 0) return 0;
    final last = widget.notes.length - 1;
    if (position.pixels >= position.maxScrollExtent - 0.5) return last;
    for (var index = last; index > 0; index--) {
      final top = _noteTop(index);
      if (top != null && top <= position.pixels + 0.5) return index;
    }
    return 0;
  }

  void _jumpTo(int index) {
    final top = _noteTop(index);
    if (top == null || !_scroll.hasClients) return;
    setState(() => _tapped = index);
    _scroll.jumpTo(top.clamp(0.0, _scroll.position.maxScrollExtent));
  }

  bool _onDrag(ScrollStartNotification start) {
    if (start.dragDetails != null && _tapped != null) {
      setState(() => _tapped = null);
    }
    return false;
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final tokens = theme.alix;
    final notes = widget.notes;
    return SafeArea(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(20, 8, 8, 20),
        child: Column(
          key: const ValueKey('notes-sheet'),
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(
                  child: Padding(
                    padding: const EdgeInsets.only(top: 12),
                    child: Text(
                      'Notes',
                      key: const ValueKey('notes-sheet-title'),
                      style: theme.textTheme.titleMedium,
                    ),
                  ),
                ),
                IconButton(
                  key: const ValueKey('notes-sheet-close'),
                  onPressed: () => Navigator.of(context).pop(),
                  icon: Icon(
                    Icons.close,
                    color: tokens.dim,
                    semanticLabel: 'Close',
                  ),
                ),
              ],
            ),
            if (notes.length > 1)
              Padding(
                padding: const EdgeInsets.only(right: 12),
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    border: Border(bottom: BorderSide(color: tokens.line)),
                  ),
                  child: Row(
                    key: const ValueKey('notes-sheet-tabs'),
                    children: [
                      for (final (index, note) in notes.indexed)
                        _NoteTab(
                          key: ValueKey('notes-tab-$index'),
                          badge: note.badge,
                          underlined: index == _underlined,
                          onTap: () => _jumpTo(index),
                        ),
                    ],
                  ),
                ),
              ),
            const SizedBox(height: 14),
            Flexible(
              child: NotificationListener<ScrollStartNotification>(
                onNotification: _onDrag,
                child: SingleChildScrollView(
                  key: const ValueKey('notes-sheet-list'),
                  controller: _scroll,
                  padding: const EdgeInsets.only(right: 12),
                  child: Column(
                    key: _listKey,
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      for (final (index, note) in notes.indexed) ...[
                        if (index > 0) const SizedBox(height: 22),
                        KeyedSubtree(
                          key: _noteKeys[index],
                          child: reviewNoteBlock(note, tokens),
                        ),
                      ],
                    ],
                  ),
                ),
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

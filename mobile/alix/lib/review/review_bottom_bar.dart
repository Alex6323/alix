import 'package:flutter/material.dart';

import 'package:alix_mobile/picker/picker_widgets.dart';
import 'package:alix_mobile/review/review_models.dart';

enum ReviewBarItem { context, hint, skip, source, hide, ask, notes }

typedef ReviewBarSlot = ({ReviewBarItem item, bool enabled});

List<ReviewBarSlot> reviewBarSlots({
  required bool answered,
  required ReviewBarOffers sitting,
  required bool hasContext,
  required bool hasHint,
  required bool canSkip,
  required bool hasSource,
  required bool askLive,
  required bool canAsk,
  required bool hasNotes,
}) {
  return [
    if (sitting.context)
      (item: ReviewBarItem.context, enabled: hasContext),
    if (!answered) ...[
      if (sitting.hints)
        (item: ReviewBarItem.hint, enabled: hasHint),
      (item: ReviewBarItem.skip, enabled: canSkip),
    ] else ...[
      if (sitting.source)
        (item: ReviewBarItem.source, enabled: hasSource),
      (item: ReviewBarItem.hide, enabled: true),
      if (askLive) (item: ReviewBarItem.ask, enabled: canAsk),
      if (sitting.notes)
        (item: ReviewBarItem.notes, enabled: hasNotes),
    ],
  ];
}

class ReviewBottomBar extends StatelessWidget {
  const ReviewBottomBar({super.key, required this.slots, required this.onTap});

  final List<ReviewBarSlot> slots;
  final ValueChanged<ReviewBarItem> onTap;

  static (Key, String, IconData) _look(ReviewBarItem item) => switch (item) {
    ReviewBarItem.context => (
      const ValueKey('bar-context'),
      'Context',
      Icons.menu_book_outlined,
    ),
    ReviewBarItem.hint => (
      const ValueKey('bar-hint'),
      'Hint',
      Icons.lightbulb_outline,
    ),
    ReviewBarItem.skip => (
      const ValueKey('bar-skip'),
      'Skip',
      Icons.skip_next_outlined,
    ),
    ReviewBarItem.source => (
      const ValueKey('bar-source'),
      'Source',
      Icons.article_outlined,
    ),
    ReviewBarItem.hide => (
      const ValueKey('bar-hide'),
      'Hide',
      Icons.visibility_off_outlined,
    ),
    ReviewBarItem.ask => (
      const ValueKey('ask-glyph'),
      'Ask',
      Icons.chat_bubble_outline,
    ),
    ReviewBarItem.notes => (
      const ValueKey('bar-notes'),
      'Notes',
      Icons.sticky_note_2_outlined,
    ),
  };

  @override
  Widget build(BuildContext context) {
    return PickerBottomBar(
      key: const ValueKey('review-bottom-bar'),
      items: [
        for (final slot in slots)
          switch (_look(slot.item)) {
            (final key, final label, final icon) => PickerBarItem(
              key: key,
              label: label,
              icon: icon,
              onPressed: slot.enabled ? () => onTap(slot.item) : null,
            ),
          },
      ],
    );
  }
}

enum PickerDepth { recognize, recall, reconstruct }

enum PickerExamAction { generate, preparing, fetching, take, result }

class PickerDeadline {
  const PickerDeadline({
    required this.date,
    required this.daysLeft,
    required this.ready,
    required this.total,
  });

  final String date;
  final int daysLeft;
  final int ready;
  final int total;
}

class PickerProfile {
  const PickerProfile({required this.libMs, required this.counters});

  final int libMs;
  final List<(String, int)> counters;
}

class PickerListing {
  const PickerListing({required this.entries, this.deadline, this.profile});

  final List<PickerEntry> entries;
  final PickerDeadline? deadline;
  final PickerProfile? profile;
}

class PickerEntry {
  const PickerEntry({
    required this.title,
    required this.path,
    required this.isWorkspace,
    required this.canSetDeadline,
    required this.due,
    required this.canRecognize,
    required this.isTrace,
    required this.mastered,
    this.passed = false,
    this.examBadge,
    this.examFilter = 'none',
    this.examChanged = false,
    required this.examDue,
    required this.examable,
    required this.locked,
    required this.progressError,
    this.icon,
    required this.indent,
    required this.tree,
    this.deadline,
    this.lastActivityMs,
    this.lastReview,
    this.lastLaunch = 'recall',
    this.continuable = false,
    this.examInProgress = false,
  });

  final String title;
  final String path;
  final bool isWorkspace;
  final bool canSetDeadline;
  final bool due;
  final bool canRecognize;
  final bool isTrace;
  final bool mastered;
  final bool passed;
  final String? examBadge;
  final String examFilter;
  final bool examChanged;
  final bool examDue;
  final bool examable;
  final bool locked;
  final bool progressError;
  final String? icon;
  final int indent;
  final String tree;
  final PickerDeadline? deadline;

  /// When this row was last reviewed, introduced, walked or examined; for a
  /// workspace or folder, the latest among its decks.
  final int? lastActivityMs;

  /// The line a marked row shows for [lastActivityMs], worded by the core.
  final String? lastReview;

  /// `recognize`, `recall`, `reconstruct` or `walk`.
  final String lastLaunch;

  /// Whether [lastLaunch] would open with at least one card.
  final bool continuable;

  /// The phone holds an ungraded exam for this deck, worked on later than
  /// any review of it.
  final bool examInProgress;
}

class PickerStrip {
  const PickerStrip({required this.cardCount, required this.tiers});

  final int cardCount;
  final List<String> tiers;
}

class PickerSearchHit {
  const PickerSearchHit({required this.root, required this.entry});

  final String root;
  final PickerEntry entry;
}

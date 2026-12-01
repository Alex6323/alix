import 'package:flutter/material.dart';

import 'package:alix_mobile/picker/picker_models.dart';
import 'package:alix_mobile/picker/picker_widgets.dart';
import 'package:alix_mobile/sync_client.dart' show SyncEntry;
import 'package:alix_mobile/theme.dart';

class PickerView extends StatelessWidget {
  const PickerView({
    super.key,
    required this.entries,
    this.isLoading = false,
    required this.deadline,
    required this.isRoot,
    required this.isMasteredView,
    required this.leading,
    this.title,
    required this.onOpenEntry,
    required this.onOpenMastered,
    required this.onAddTutorial,
    this.syncStatus,
    this.onOpenSyncReport,
    this.onSyncAll,
    this.syncBusy = false,
    this.pairedLabel,
    this.pairedEntries = const [],
    this.onOpenPairedEntry,
    this.availableEntries = const [],
    this.onPullAvailable,
    this.stripFor,
    this.onOpenSearch,
    this.searchOpen = false,
    this.isSearching = false,
    this.searchHits,
    this.onQueryChanged,
    this.onCloseSearch,
    this.onOpenSearchHit,
    this.onSwitchDesktop,
    this.onOpenLast,
    this.onWorkspaceSheet,
  });

  final List<PickerEntry> entries;
  final bool isLoading;
  final PickerDeadline? deadline;
  final bool isRoot;
  final bool isMasteredView;
  final Widget leading;
  final String? title;
  final ValueChanged<PickerEntry> onOpenEntry;
  final ValueChanged<List<PickerEntry>> onOpenMastered;
  final VoidCallback onAddTutorial;

  /// One line under the paired heading while a sync cycle runs or its
  /// report is unread; tapping it opens the report.
  final String? syncStatus;
  final VoidCallback? onOpenSyncReport;

  /// Syncs every entry under [pairedLabel] at once, from the bottom bar;
  /// [syncBusy] holds it while a cycle runs.
  final VoidCallback? onSyncAll;
  final bool syncBusy;

  /// The active paired desktop's label, shown as a subdued group heading
  /// above [pairedEntries] and [availableEntries]. Null unless a pairing is
  /// active and this is the root screen.
  final String? pairedLabel;

  /// The paired desktop's own pulled top-level entries, listed below
  /// [entries] under [pairedLabel] rather than merged into them.
  final List<PickerEntry> pairedEntries;
  final ValueChanged<PickerEntry>? onOpenPairedEntry;

  /// Desktop entries this phone has never pulled, shown under
  /// [pairedLabel] below [pairedEntries].
  final List<SyncEntry> availableEntries;
  final ValueChanged<String>? onPullAvailable;

  final PickerStrip? Function(String path)? stripFor;

  final VoidCallback? onOpenSearch;
  final bool searchOpen;
  final bool isSearching;

  final List<PickerSearchHit>? searchHits;
  final ValueChanged<String>? onQueryChanged;
  final VoidCallback? onCloseSearch;
  final ValueChanged<PickerSearchHit>? onOpenSearchHit;

  /// The bottom bar's further controls, each shown only while set.
  final VoidCallback? onSwitchDesktop;
  final void Function(PickerEntry entry, {required bool paired})? onOpenLast;
  final VoidCallback? onWorkspaceSheet;

  /// The row Continue opens: the latest among the rows the screen shows.
  ({String path, VoidCallback open})? _lastRow(List<PickerEntry> active) {
    final open = onOpenLast;
    if (open == null) return null;
    ({String path, VoidCallback open})? last;
    var lastAt = -1;
    void offer(PickerEntry entry, VoidCallback open) {
      final at = entry.lastActivityMs;
      if (at == null || at <= lastAt) return;
      lastAt = at;
      last = (path: entry.path, open: open);
    }

    if (isSearching) {
      for (final hit in searchHits ?? const <PickerSearchHit>[]) {
        offer(hit.entry, () => onOpenSearchHit?.call(hit));
      }
      return last;
    }
    for (final entry in active) {
      offer(entry, () => open(entry, paired: false));
    }
    for (final entry in pairedEntries) {
      offer(entry, () => open(entry, paired: true));
    }
    return last;
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final splitMastered = isRoot && !isMasteredView;
    final active = splitMastered
        ? entries.where((entry) => !entry.mastered).toList()
        : entries;
    final mastered = splitMastered
        ? entries.where((entry) => entry.mastered).toList()
        : const <PickerEntry>[];
    final barTitle = isMasteredView ? 'Mastered 🎉' : (isRoot ? null : title);
    final last = _lastRow(active);
    final lastPath = last?.path;
    final barItems = [
      if (onOpenSearch case final open?)
        PickerBarItem(
          key: const Key('bar-search'),
          label: 'Search',
          icon: Icons.search,
          onPressed: searchOpen ? onCloseSearch : open,
        ),
      if (onSwitchDesktop case final open?)
        PickerBarItem(
          key: const Key('bar-desktop'),
          label: 'Server',
          icon: Icons.dns_outlined,
          onPressed: open,
        ),
      if (onSyncAll case final sync?)
        PickerBarItem(
          key: const Key('bar-sync'),
          label: 'Sync',
          icon: Icons.sync,
          accent: true,
          onPressed: syncBusy ? null : sync,
        ),
      if (onWorkspaceSheet case final open?)
        PickerBarItem(
          key: const Key('bar-workspace'),
          label: 'Settings',
          icon: Icons.tune,
          onPressed: open,
        ),
      if (onOpenLast != null)
        PickerBarItem(
          key: const Key('bar-continue'),
          label: 'Continue',
          icon: Icons.not_started_outlined,
          onPressed: last?.open,
        ),
    ];
    return Scaffold(
      appBar: alixAppBar(
        context,
        leading: leading,
        title: barTitle == null ? null : PickerTitle(text: barTitle),
      ),
      bottomNavigationBar: barItems.isEmpty
          ? null
          : PickerBottomBar(items: barItems),
      body: ListView(
        // The first row sits off the bar by the same 6 that separates rows
        // from each other, so the bar reads as one more edge in the rhythm.
        padding: const EdgeInsets.fromLTRB(16, 6, 16, 24),
        children: [
          if (searchOpen)
            PickerSearchField(
              onChanged: (query) => onQueryChanged?.call(query),
              onClose: () => onCloseSearch?.call(),
            ),
          if (isSearching)
            ..._searchResults(lastPath)
          else
            ..._listing(theme, active, mastered, lastPath),
        ],
      ),
    );
  }

  List<Widget> _searchResults(String? lastPath) {
    final hits = searchHits;
    if (hits == null) return const [];
    if (hits.isEmpty) return const [PickerSearchEmpty()];
    return [
      for (final hit in hits)
        PickerDeckRow(
          entry: hit.entry,
          strip: stripFor?.call(hit.entry.path),
          flat: true,
          isLast: hit.entry.path == lastPath,
          onTap: () => onOpenSearchHit?.call(hit),
          onLongPress: _longPress(hit.entry),
        ),
    ];
  }

  List<Widget> _listing(
    ThemeData theme,
    List<PickerEntry> active,
    List<PickerEntry> mastered,
    String? lastPath,
  ) {
    return [
      if (deadline case final value? when !isRoot)
        PickerDeadlineLede(deadline: value),
      if (isLoading || (entries.isEmpty && isRoot && pairedLabel != null))
        const SizedBox.shrink()
      else if (entries.isEmpty)
        PickerEmptyHint(
          atRoot: isRoot && !isMasteredView,
          onAddTutorial: onAddTutorial,
        )
      else ...[
        for (final entry in active)
          PickerDeckRow(
            entry: entry,
            strip: stripFor?.call(entry.path),
            isLast: entry.path == lastPath,
            onTap: () => onOpenEntry(entry),
            onLongPress: _longPress(entry),
          ),
        if (mastered.isNotEmpty)
          PickerMasteredAffordance(
            count: mastered.length,
            onTap: () => onOpenMastered(mastered),
          ),
      ],
      if (pairedLabel case final label?) ...[
        const SizedBox(height: 8),
        PickerPairedHeading(label: label),
        if (syncStatus case final status?)
          InkWell(
            key: const Key('sync-status'),
            onTap: onOpenSyncReport,
            child: Padding(
              padding: const EdgeInsets.fromLTRB(2, 0, 2, 10),
              child: Text(
                status,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(fontSize: 12, color: theme.alix.dim),
              ),
            ),
          ),
        for (final entry in pairedEntries)
          PickerDeckRow(
            entry: entry,
            strip: stripFor?.call(entry.path),
            isLast: entry.path == lastPath,
            onTap: () => onOpenPairedEntry?.call(entry),
            onLongPress: _longPress(entry),
          ),
        for (final entry in availableEntries)
          PickerAvailableEntryRow(
            entry: entry,
            onTap: () => onPullAvailable?.call(entry.name),
          ),
      ],
    ];
  }

  VoidCallback? _longPress(PickerEntry entry) {
    if (entry.isTrace) return null;
    // Claimed so the gesture arena does not resolve it as a tap.
    return () {};
  }
}

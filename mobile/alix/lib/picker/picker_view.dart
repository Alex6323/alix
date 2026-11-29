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

  ({PickerEntry entry, bool paired})? _lastRow() {
    ({PickerEntry entry, bool paired})? last;
    for (final (rows, paired) in [(entries, false), (pairedEntries, true)]) {
      for (final entry in rows) {
        final at = entry.lastActivityMs;
        if (at == null) continue;
        if (last == null || at > last.entry.lastActivityMs!) {
          last = (entry: entry, paired: paired);
        }
      }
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
    final barItems = [
      if (onOpenSearch case final open?)
        PickerBarItem(
          key: const Key('bar-search'),
          tooltip: 'Search',
          icon: Icons.search,
          onPressed: searchOpen ? onCloseSearch : open,
        ),
      if (onSwitchDesktop case final open?)
        PickerBarItem(
          key: const Key('bar-desktop'),
          tooltip: 'Paired desktop',
          icon: Icons.dns_outlined,
          onPressed: open,
        ),
      if (onSyncAll case final sync?)
        PickerBarItem(
          key: const Key('bar-sync'),
          tooltip: 'Sync',
          icon: Icons.sync,
          accent: true,
          onPressed: syncBusy ? null : sync,
        ),
      if (onWorkspaceSheet case final open?)
        PickerBarItem(
          key: const Key('bar-workspace'),
          tooltip: 'Workspace settings',
          icon: Icons.tune,
          onPressed: open,
        ),
    ];
    final last = isMasteredView || searchOpen || onOpenLast == null
        ? null
        : _lastRow();
    return Scaffold(
      appBar: alixAppBar(
        context,
        leading: leading,
        title: barTitle == null ? null : PickerTitle(text: barTitle),
      ),
      bottomNavigationBar: last == null && barItems.isEmpty
          ? null
          : Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                if (last case final last?)
                  PickerLastRow(
                    title: last.entry.isWorkspace
                        ? last.entry.lastDeckTitle ?? last.entry.title
                        : last.entry.title,
                    workspace:
                        last.entry.isWorkspace &&
                            last.entry.lastDeckTitle != null
                        ? last.entry.title
                        : null,
                    onTap: () =>
                        onOpenLast?.call(last.entry, paired: last.paired),
                    atScreenBottom: barItems.isEmpty,
                  ),
                if (barItems.isNotEmpty) PickerBottomBar(items: barItems),
              ],
            ),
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
            ..._searchResults()
          else
            ..._listing(theme, active, mastered),
        ],
      ),
    );
  }

  List<Widget> _searchResults() {
    final hits = searchHits;
    if (hits == null) return const [];
    if (hits.isEmpty) return const [PickerSearchEmpty()];
    return [
      for (final hit in hits)
        PickerDeckRow(
          entry: hit.entry,
          strip: stripFor?.call(hit.entry.path),
          flat: true,
          onTap: () => onOpenSearchHit?.call(hit),
          onLongPress: _longPress(hit.entry),
        ),
    ];
  }

  List<Widget> _listing(
    ThemeData theme,
    List<PickerEntry> active,
    List<PickerEntry> mastered,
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

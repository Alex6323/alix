import 'dart:convert';

import 'package:flutter/material.dart';

import 'package:alix_mobile/picker/picker_models.dart';
import 'package:alix_mobile/picker/picker_widgets.dart';
import 'package:alix_mobile/sync_client.dart' show SyncEntry;
import 'package:alix_mobile/theme.dart';

typedef PickerMenuEntry = ({String label, IconData icon, VoidCallback onSelected});

typedef _LastRow = ({String path, VoidCallback? open});

class PickerView extends StatelessWidget {
  const PickerView({
    super.key,
    required this.entries,
    this.isLoading = false,
    required this.deadline,
    required this.isRoot,
    this.leading,
    this.menu = const [],
    this.title,
    required this.onOpenEntry,
    required this.onAddTutorial,
    this.syncStatus,
    this.syncNotices,
    this.onOpenSyncReport,
    this.onSync,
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
    this.onNew,
    this.newEnabled = false,
  });

  final List<PickerEntry> entries;
  final bool isLoading;
  final PickerDeadline? deadline;
  final bool isRoot;
  /// Null on the main list, where the wordmark sits at the left edge.
  final Widget? leading;

  /// The main list's three-dot menu, in order; empty hides the button.
  final List<PickerMenuEntry> menu;
  final String? title;
  final ValueChanged<PickerEntry> onOpenEntry;
  final VoidCallback onAddTutorial;

  /// One line under the paired heading while a sync cycle runs or its
  /// report is unread; tapping it opens the report.
  final String? syncStatus;

  /// The messenger a finished sync's brief notice is shown through. It
  /// wraps the list alone, so a notice never joins the app-wide queue.
  final GlobalKey<ScaffoldMessengerState>? syncNotices;
  final VoidCallback? onOpenSyncReport;

  /// The bar's Sync: on the main list every entry under [pairedLabel], in
  /// a workspace that workspace alone. [syncBusy] holds it while a cycle
  /// runs.
  final VoidCallback? onSync;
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

  /// The bottom bar's further controls, each dimmed in its slot while unset.
  final VoidCallback? onSwitchDesktop;
  final void Function(
    PickerEntry entry, {
    required bool paired,
    String? hitRoot,
  })?
  onOpenLast;
  final VoidCallback? onWorkspaceSheet;

  /// Generates a deck on the paired server; set while a pairing exists
  /// and held while [newEnabled] is false (the server is out of reach).
  final VoidCallback? onNew;
  final bool newEnabled;

  /// The marked row: the latest among the rows the screen shows. Continue
  /// opens it while [_LastRow.open] is set.
  _LastRow? _lastRow() {
    final open = onOpenLast;
    if (open == null) return null;
    _LastRow? last;
    var lastAt = -1;
    void offer(PickerEntry entry, VoidCallback open) {
      final at = entry.lastActivityMs;
      if (at == null || at <= lastAt) return;
      lastAt = at;
      last = (
        path: entry.path,
        open: entry.isWorkspace || entry.continuable || entry.examInProgress
            ? open
            : null,
      );
    }

    if (isSearching) {
      for (final hit in searchHits ?? const <PickerSearchHit>[]) {
        offer(
          hit.entry,
          () => open(hit.entry, paired: false, hitRoot: hit.root),
        );
      }
      return last;
    }
    for (final entry in entries) {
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
    final barTitle = isRoot ? null : title;
    final last = _lastRow();
    final lastPath = last?.path;
    final barItems = [
      PickerBarItem(
        key: const Key('bar-search'),
        label: 'Search',
        icon: Icons.search,
        onPressed: searchOpen ? onCloseSearch : onOpenSearch,
      ),
      if (isRoot)
        PickerBarItem(
          key: const Key('bar-desktop'),
          label: 'Switch',
          icon: Icons.swap_horiz,
          onPressed: onSwitchDesktop,
        )
      else
        PickerBarItem(
          key: const Key('bar-workspace'),
          label: 'Configure',
          icon: Icons.tune,
          onPressed: onWorkspaceSheet,
        ),
      PickerBarItem(
        key: const Key('bar-continue'),
        label: 'Continue',
        icon: Icons.not_started_outlined,
        brand: true,
        onPressed: last?.open,
      ),
      PickerBarItem(
        key: const Key('bar-sync'),
        label: 'Sync',
        icon: Icons.sync,
        onPressed: syncBusy ? null : onSync,
      ),
      PickerBarItem(
        key: const Key('bar-new'),
        label: 'Add',
        icon: Icons.add,
        onPressed: newEnabled ? onNew : null,
      ),
    ];
    return PopScope(
      canPop: !searchOpen,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) onCloseSearch?.call();
      },
      child: _scaffold(context, theme, barTitle, barItems, lastPath),
    );
  }

  Widget _scaffold(
    BuildContext context,
    ThemeData theme,
    String? barTitle,
    List<PickerBarItem> barItems,
    String? lastPath,
  ) {
    final own = [
      if (searchOpen)
        PickerSearchField(
          onChanged: (query) => onQueryChanged?.call(query),
          onClose: () => onCloseSearch?.call(),
        ),
      if (isSearching) ..._searchResults(lastPath) else ..._listing(lastPath),
    ];
    final pairedLabel = isSearching ? null : this.pairedLabel;
    final paired = pairedLabel == null
        ? const <Widget>[]
        : _pairedRows(lastPath);
    return Scaffold(
      appBar: alixAppBar(
        context,
        leading: leading ?? const SizedBox(width: 16),
        leadingWidth: leading == null ? 16 : 56,
        title: barTitle == null ? null : PickerTitle(text: barTitle),
        actions: [
          if (menu.isNotEmpty)
            PopupMenuButton<VoidCallback>(
              key: const Key('picker-menu'),
              icon: const Icon(Icons.more_vert),
              onSelected: (open) => open(),
              itemBuilder: (_) => [
                for (final entry in menu)
                  PopupMenuItem(
                    value: entry.onSelected,
                    child: Row(
                      children: [
                        Icon(entry.icon, size: 22),
                        const SizedBox(width: 16),
                        Flexible(
                          child: Text(
                            entry.label,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                          ),
                        ),
                      ],
                    ),
                  ),
              ],
            ),
        ],
      ),
      bottomNavigationBar: PickerBottomBar(items: barItems),
      body: _withNotices(CustomScrollView(
        semanticChildCount:
            own.length + (pairedLabel == null ? 0 : 1 + paired.length),
        slivers: [
          SliverPadding(
            // The first row sits off the bar by the same 6 that separates
            // rows from each other, so the bar reads as one more edge in
            // the rhythm.
            padding: const EdgeInsets.fromLTRB(16, 6, 16, 0),
            sliver: SliverList.list(children: own),
          ),
          if (pairedLabel != null)
            SliverMainAxisGroup(
              slivers: [
                PinnedHeaderSliver(
                  child: IndexedSemantics(
                    index: own.length,
                    child: _pairedHeader(theme, pairedLabel),
                  ),
                ),
                SliverPadding(
                  padding: const EdgeInsets.symmetric(horizontal: 16),
                  sliver: SliverList(
                    delegate: SliverChildListDelegate(
                      paired,
                      semanticIndexOffset: own.length + 1,
                    ),
                  ),
                ),
              ],
            ),
          // Breathing room after the last row, only where the rows already
          // need scrolling: on a list that fits it would be the one thing
          // that scrolls.
          SliverLayoutBuilder(
            builder: (_, constraints) => SliverToBoxAdapter(
              child: SizedBox(
                height:
                    constraints.precedingScrollExtent >
                        constraints.viewportMainAxisExtent
                    ? 24
                    : 0,
              ),
            ),
          ),
        ],
      )),
    );
  }

  Widget _withNotices(Widget list) {
    final notices = syncNotices;
    if (notices == null) return list;
    return ScaffoldMessenger(
      key: notices,
      child: Scaffold(
        backgroundColor: Colors.transparent,
        resizeToAvoidBottomInset: false,
        body: list,
      ),
    );
  }

  Widget _pairedHeader(ThemeData theme, String label) {
    return ColoredBox(
      color: theme.scaffoldBackgroundColor,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: [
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
          ],
        ),
      ),
    );
  }

  List<Widget> _pairedRows(String? lastPath) {
    final available = [...availableEntries]
      ..sort(
        (a, b) => _shownOrder(
          a.kind == 'workspace',
          a.name,
          b.kind == 'workspace',
          b.name,
        ),
      );
    var next = 0;
    final rows = <Widget>[];
    void addAvailable(SyncEntry entry) => rows.add(
      PickerAvailableEntryRow(
        entry: entry,
        onTap: () => onPullAvailable?.call(entry.name),
      ),
    );
    for (final entry in pairedEntries) {
      while (entry.indent == 0 &&
          next < available.length &&
          _shownOrder(
                available[next].kind == 'workspace',
                available[next].name,
                entry.isWorkspace,
                entry.title,
              ) <
              0) {
        addAvailable(available[next++]);
      }
      rows.add(
        PickerDeckRow(
          entry: entry,
          strip: stripFor?.call(entry.path),
          isLast: entry.path == lastPath,
          onTap: () => onOpenPairedEntry?.call(entry),
          onLongPress: _longPress(entry),
        ),
      );
    }
    while (next < available.length) {
      addAvailable(available[next++]);
    }
    return rows;
  }

  static int _shownOrder(bool aFolder, String a, bool bFolder, String b) {
    if (aFolder != bFolder) return aFolder ? -1 : 1;
    final folded = _naturalOrder(a.toLowerCase(), b.toLowerCase());
    return folded != 0 ? folded : _naturalOrder(a, b);
  }

  // Byte order with digit runs compared as numbers, as the core orders
  // the titles it lists.
  static int _naturalOrder(String a, String b) {
    final left = utf8.encode(a), right = utf8.encode(b);
    bool digit(int byte) => byte >= 0x30 && byte <= 0x39;
    var li = 0, ri = 0;
    while (li < left.length && ri < right.length) {
      if (digit(left[li]) && digit(right[ri])) {
        var le = li, re = ri;
        while (le < left.length && digit(left[le])) {
          le++;
        }
        while (re < right.length && digit(right[re])) {
          re++;
        }
        var ls = li, rs = ri;
        while (ls < le && left[ls] == 0x30) {
          ls++;
        }
        while (rs < re && right[rs] == 0x30) {
          rs++;
        }
        var order = (le - ls).compareTo(re - rs);
        for (var i = 0; order == 0 && i < le - ls; i++) {
          order = left[ls + i].compareTo(right[rs + i]);
        }
        if (order == 0) order = (le - li).compareTo(re - ri);
        if (order != 0) return order;
        li = le;
        ri = re;
        continue;
      }
      final order = left[li].compareTo(right[ri]);
      if (order != 0) return order;
      li++;
      ri++;
    }
    return left.length.compareTo(right.length);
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

  List<Widget> _listing(String? lastPath) {
    return [
      if (deadline case final value? when !isRoot)
        PickerDeadlineLede(deadline: value),
      if (isLoading || (entries.isEmpty && isRoot && pairedLabel != null))
        const SizedBox.shrink()
      else if (entries.isEmpty)
        PickerEmptyHint(atRoot: isRoot, onAddTutorial: onAddTutorial)
      else ...[
        for (final entry in entries)
          PickerDeckRow(
            entry: entry,
            strip: stripFor?.call(entry.path),
            isLast: entry.path == lastPath,
            onTap: () => onOpenEntry(entry),
            onLongPress: _longPress(entry),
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

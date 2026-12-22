use super::super::*;

pub(in crate::serve) fn get_health(state: &AppState, head: &RequestHead) -> Reply {
    respond_json(
        head,
        &HealthDto {
            app: "alix",
            profile: state.shared.profile.clone(),
        },
    )
}

pub(in crate::serve) fn get_version(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let catalog = &state.catalog;
    match catalog.sync_root() {
        Some(Ok(root)) => respond_json(
            head,
            &VersionDto {
                version: env!("CARGO_PKG_VERSION"),
                commit: crate::COMMIT,
                root_id: root.root_id,
                profile: root.profile,
                host: host_label(&gethostname::gethostname().to_string_lossy()),
            },
        ),
        Some(Err(error)) => respond_sync_failure(head, &error),
        None => respond_status(head, 503),
    }
}

pub(in crate::serve) fn get_sync_entries(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let catalog = &state.catalog;
    match catalog.sync_snapshot() {
        None => respond_status(head, 503),
        Some(Err(error)) => respond_sync_failure(head, &error),
        Some(Ok(snapshot)) => {
            let entries = snapshot
                .catalog
                .entries()
                .iter()
                .map(|entry| SyncEntryDto {
                    name: entry.name.clone(),
                    kind: entry.kind.clone(),
                    members: entry.members,
                    unpacked_bytes: entry.unpacked_bytes,
                    fingerprint: entry.fingerprint.clone(),
                    left_out: entry.left_out.clone(),
                })
                .collect();
            respond_json(
                head,
                &SyncEntriesDto {
                    root_id: snapshot.root.root_id,
                    entries,
                },
            )
        }
    }
}

#[derive(serde::Deserialize)]
struct PullQuery {
    entry: Option<String>,
}

#[derive(serde::Deserialize)]
struct PushQuery {
    deck: Option<String>,
}

pub(in crate::serve) fn get_sync_pull(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let catalog = &state.catalog;
    let name = match query::<PullQuery>(head) {
        Ok(PullQuery { entry: Some(name) }) if !name.is_empty() => name,
        Ok(_) => return respond_status(head, 400),
        Err(reply) => return reply,
    };
    let snapshot = match catalog.sync_snapshot() {
        None => {
            return respond_status(head, 503);
        }
        Some(Err(error)) => {
            return respond_sync_failure(head, &error);
        }
        Some(Ok(snapshot)) => snapshot,
    };
    if !matches!(
        snapshot.catalog.entry(&name),
        crate::sync::EntryLookup::One(_)
    ) {
        return respond_status(head, 400);
    }
    let archive = match build_sync_pull_archive(&snapshot, &name) {
        Ok(archive) => archive,
        Err(error) => {
            return respond_sync_failure(head, &error);
        }
    };
    let SyncPullArchive {
        temp,
        file,
        length,
        path: _path,
    } = archive;
    respond_download_file(
        file,
        length,
        temp,
        "application/zip",
        &format!("{name}.zip"),
    )
}

pub(in crate::serve) struct SyncPushHeaders {
    root: SyncRootSnapshot,
    pulled_revision: Option<u64>,
}

pub(in crate::serve) fn post_sync_push_headers(
    state: &AppState,
    head: &RequestHead,
) -> Result<SyncPushHeaders, Reply> {
    let catalog = &state.catalog;
    let root = match catalog.sync_root() {
        None => {
            return Err(respond_status(head, 503));
        }
        Some(Err(error)) => {
            return Err(respond_sync_failure(head, &error));
        }
        Some(Ok(root)) => root,
    };
    if head.header("X-Alix-Root") != Some(root.root_id.as_str()) {
        return Err(respond_json_status(
            head,
            412,
            &SyncRootDto {
                root_id: root.root_id,
            },
        ));
    }
    let Some(pulled_revision) = parse_pulled_revision(head.header("X-Alix-Pulled-Revision")) else {
        return Err(respond_status(head, 400));
    };
    Ok(SyncPushHeaders {
        root,
        pulled_revision,
    })
}

pub(in crate::serve) fn post_sync_push(
    state: &AppState,
    head: &RequestHead,
    headers: SyncPushHeaders,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let catalog = &state.catalog;
    let SyncPushHeaders {
        root,
        pulled_revision,
    } = headers;
    let Some(bytes) = request_body.into_bytes() else {
        return respond_status(head, 413);
    };
    let deck_id = match query::<PushQuery>(head) {
        Ok(PushQuery {
            deck: Some(deck_id),
        }) if !deck_id.is_empty() => deck_id,
        Ok(_) => return respond_status(head, 400),
        Err(reply) => return reply,
    };
    let document = match crate::store::ValidatedDeckDocument::parse(&bytes, &deck_id) {
        Ok(document) => document,
        Err(_) => {
            return respond_status(head, 400);
        }
    };
    let snapshot = match catalog.sync_snapshot_for(root) {
        None => {
            return respond_status(head, 503);
        }
        Some(Err(error)) => {
            return respond_sync_failure(head, &error);
        }
        Some(Ok(SyncSnapshotFor::RootChanged(current))) => {
            return respond_json_status(
                head,
                412,
                &SyncRootDto {
                    root_id: current.root_id,
                },
            );
        }
        Some(Ok(SyncSnapshotFor::Same(snapshot))) => snapshot,
    };
    match study.sync_push(snapshot.catalog, deck_id.clone(), pulled_revision, document) {
        None => respond_status(head, 503),
        Some(SyncPushReply::Accepted { revision }) => {
            respond_json(head, &SyncPushDto { deck_id, revision })
        }
        Some(SyncPushReply::Conflict {
            desktop_revision,
            pulled_revision,
            desktop_writer,
        }) => respond_json_status(
            head,
            409,
            &SyncConflictDto {
                deck_id,
                desktop_revision,
                pulled_revision,
                desktop_writer,
            },
        ),
        Some(SyncPushReply::Missing) => respond_status(head, 404),
        Some(SyncPushReply::Ambiguous) => respond_status(head, 400),
        Some(SyncPushReply::Failed(error)) => respond_sync_failure(head, &error),
    }
}

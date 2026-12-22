use super::super::*;

pub(in crate::serve) fn get_keys(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let keys = &state.shared.keys;
    respond_json(head, keys)
}

pub(in crate::serve) fn get_bug_report(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let auth = &state.shared.auth;
    let config_files = &state.shared.config_files;
    let log_path = &state.shared.log_path;
    let report_root = &state.shared.report_root;
    let result = (|| -> Result<(Vec<u8>, String)> {
        let stage = tempfile::tempdir()?;
        let home = directories::BaseDirs::new()
            .ok_or_else(|| anyhow!("cannot determine the home directory"))?;
        let tokens = auth.iter().cloned().collect::<Vec<_>>();
        let log_paths = log_path.iter().cloned().collect::<Vec<_>>();
        let bundle = crate::bug_report::write_bundle_with(&crate::bug_report::BundleOptions {
            root: report_root,
            out_dir: stage.path(),
            config_files,
            log_paths: &log_paths,
            include_deck: None,
            home: home.home_dir(),
            tokens: &tokens,
            now_ms: crate::time::now_ms(),
        })?;
        let filename = bundle
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| anyhow!("bug report filename is not portable"))?
            .to_string();
        Ok((std::fs::read(bundle.path)?, filename))
    })();
    match result {
        Ok((bytes, filename)) => respond_download(bytes, "application/zip", &filename),
        Err(error) => respond_error(head, 500, &error),
    }
}

pub(in crate::serve) fn get_pair(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let pair = &state.shared.pair;
    let svg = if pair.lan {
        crate::qr::svg(&pair.url)
    } else {
        None
    };
    respond_json(
        head,
        &PairDto {
            url: pair.url.clone(),
            svg,
            lan: pair.lan,
        },
    )
}

pub(in crate::serve) fn get_browse_keys(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let browse_keys = &state.shared.browse_keys;
    respond_json(head, browse_keys)
}

pub(in crate::serve) fn get_picker_keys(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let picker_keys = &state.shared.picker_keys;
    respond_json(head, picker_keys)
}

pub(in crate::serve) fn get_ask_info(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let ask_info = &state.shared.ask_info;
    respond_json(head, ask_info)
}

// The store path comes from the owner and the decks root
// from a brief residual lock; the version-probe
// subprocesses run without holding either, so a parked
// probe cannot stall stateful requests.
pub(in crate::serve) fn get_doctor(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let catalog = &state.catalog;
    let ask_cfg = &state.shared.ask_cfg;
    let config_files = &state.shared.config_files;
    let log_path = &state.shared.log_path;
    let Some(store_path) = study.store_path() else {
        return respond_status(head, 503);
    };
    let Some(decks_root) = catalog.decks_root() else {
        return respond_status(head, 503);
    };
    let (cfg, _) = doctor::check_config(config_files);
    let rows = vec![
        cfg,
        doctor::check_log(log_path.clone()),
        doctor::check_store(store_path),
        doctor::check_decks(&decks_root),
        doctor::check_binary(
            "backend",
            &ask_cfg.command,
            "the AI features (tutor, exam, generate)",
            "install it and log in — or switch `[ask] backend` in the config",
        ),
        doctor::check_binary(
            "share",
            "wormhole",
            "sharing (`alix share`/`receive`)",
            "install magic-wormhole (e.g. `pipx install magic-wormhole`, or your package manager)",
        ),
    ]
    .into_iter()
    .map(DoctorRowDto::from)
    .collect();
    respond_json(head, &DoctorDto { rows })
}

pub(in crate::serve) fn get_decks(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let catalog = &state.catalog;
    let Some(projection) = study.projection() else {
        return respond_status(head, 503);
    };
    match catalog.list(projection) {
        None => respond_status(head, 503),
        Some(Ok(dto)) => respond_json(head, &dto),
        Some(Err(e)) => {
            eprintln!("deck listing failed for {e}");
            respond_status(head, 500)
        }
    }
}

pub(in crate::serve) fn post_select(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let catalog = &state.catalog;
    let sel = parse_selection(&request_body).and_then(|(name, opts)| {
        catalog
            .resolve_path(name)
            .flatten()
            .map(|deck| Selection { deck, opts })
    });
    match sel {
        Some(sel) => match study.select(vec![sel.deck], sel.opts) {
            None => respond_status(head, 503),
            Some(Transition::Rejected) => respond_status(head, 400),
            Some(Transition::FlushFailed) => respond_status(head, 500),
            Some(Transition::Done((dto, record))) => {
                if let Some(paths) = record {
                    catalog.record_recent(paths);
                }
                match dto {
                    SelectedDto::Trace(dto) => respond_json(head, &dto),
                    SelectedDto::Review(dto) => respond_json(head, &dto),
                }
            }
        },
        None => respond_status(head, 400),
    }
}

pub(in crate::serve) fn post_browse(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let catalog = &state.catalog;
    let sel = parse_selection(&request_body).and_then(|(name, opts)| {
        catalog
            .resolve_path(name)
            .flatten()
            .map(|deck| Selection { deck, opts })
    });
    match sel {
        Some(sel) => match study.browse(vec![sel.deck]) {
            None => respond_status(head, 503),
            Some(Transition::Rejected) => respond_status(head, 400),
            Some(Transition::FlushFailed) => respond_status(head, 500),
            Some(Transition::Done(dto)) => respond_json(head, &dto),
        },
        None => respond_status(head, 400),
    }
}

pub(in crate::serve) fn post_deck_drawer(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let catalog = &state.catalog;
    let sel = parse_selection(&request_body).and_then(|(name, opts)| {
        catalog
            .resolve_path(name)
            .flatten()
            .map(|deck| Selection { deck, opts })
    });
    match sel {
        Some(sel) => match study.deck_drawer(sel.deck) {
            Some(dto) => respond_json(head, &dto),
            None => respond_status(head, 503),
        },
        None => respond_json(head, &DeckDrawerDto::default()),
    }
}

pub(in crate::serve) fn post_reset(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let catalog = &state.catalog;
    #[derive(Deserialize)]
    struct Body {
        deck: String,
    }
    let Some(body) = json_body::<Body>(&request_body) else {
        return respond_status(head, 400);
    };
    let Some(resolved) = catalog.resolve(body.deck.clone()) else {
        return respond_status(head, 503);
    };
    let paths = match resolved {
        Resolved::One(p) => vec![p],
        Resolved::Many { files, .. } => files,
        Resolved::Ambiguous | Resolved::Unknown => {
            return respond_status(head, 400);
        }
    };
    match study.reset(body.deck, paths) {
        None => respond_status(head, 503),
        Some(Transition::Done(dto)) => respond_json(head, &dto),
        Some(Transition::Rejected) => respond_status(head, 400),
        Some(Transition::FlushFailed) => respond_status(head, 500),
    }
}

pub(in crate::serve) fn post_library_remove_preview(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let catalog = &state.catalog;
    #[derive(Deserialize)]
    struct Body {
        name: String,
    }
    let Some(body) = json_body::<Body>(&request_body) else {
        return respond_status(head, 400);
    };
    let Some(resolved) = catalog.resolve(body.name.clone()) else {
        return respond_status(head, 503);
    };
    let Some(target) = library_target(body.name, resolved) else {
        return respond_status(head, 400);
    };
    match study.removal_preview(target) {
        None => respond_status(head, 503),
        Some(Transition::Done(dto)) => respond_json(head, &dto),
        Some(Transition::Rejected) => respond_status(head, 400),
        Some(Transition::FlushFailed) => respond_status(head, 500),
    }
}

pub(in crate::serve) fn post_library_remove(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let catalog = &state.catalog;
    #[derive(Deserialize)]
    struct Body {
        name: String,
    }
    let Some(body) = json_body::<Body>(&request_body) else {
        return respond_status(head, 400);
    };
    let Some(resolved) = catalog.resolve(body.name.clone()) else {
        return respond_status(head, 503);
    };
    let Some(target) = library_target(body.name, resolved) else {
        return respond_status(head, 400);
    };
    let recent_paths = target.recent_paths();
    match study.remove_library(target) {
        None => respond_status(head, 503),
        Some(RemovalOutcome::Rejected) => respond_status(head, 400),
        Some(RemovalOutcome::Busy) => respond_status(head, 409),
        Some(RemovalOutcome::FlushFailed) => respond_status(head, 500),
        Some(RemovalOutcome::Done(dto)) => {
            #[cfg(test)]
            state.park("between POST /api/library/remove");
            match catalog.forget_recent(recent_paths) {
                None => respond_status(head, 503),
                Some(Ok(())) => respond_json(head, &dto),
                Some(Err(error)) => {
                    eprintln!(
                        "warning: could not update recent history after removing {}: {error}",
                        dto.target
                    );
                    respond_json_status(
                        head,
                        500,
                        &RemovalFailureDto {
                            target: dto.target,
                            error: "removal incomplete",
                            completed: dto.removed,
                            failed: "recent.json".to_string(),
                            recovery: "Run alix doctor to inspect and repair the remaining artifacts.",
                        },
                    )
                }
            }
        }
        Some(RemovalOutcome::Failed {
            dto,
            target_removed,
        }) => {
            if target_removed {
                if let Some(Err(error)) = catalog.forget_recent(recent_paths) {
                    eprintln!(
                        "warning: could not update recent history after partial removal: {error}"
                    );
                }
            } else {
                catalog.invalidate_content();
            }
            respond_json_status(head, 500, &dto)
        }
    }
}

pub(in crate::serve) fn post_workspace_deadline(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let catalog = &state.catalog;
    // A missing `date` key is a 400; an explicit JSON `null` is
    // the clear signal (serde's "double option" idiom).
    fn deserialize_some<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Option::<String>::deserialize(deserializer).map(Some)
    }
    #[derive(Deserialize)]
    struct Body {
        name: String,
        #[serde(default, deserialize_with = "deserialize_some")]
        date: Option<Option<String>>,
    }
    let Some(body) = json_body::<Body>(&request_body) else {
        return respond_status(head, 400);
    };
    let date = match body.date {
        None => {
            return respond_status(head, 400);
        }
        Some(None) => None,
        Some(Some(s)) => match chrono::NaiveDate::parse_from_str(&s, "%Y-%m-%d") {
            Ok(d) => Some(d),
            Err(_) => {
                return respond_status(head, 400);
            }
        },
    };
    let Some(projection) = study.projection() else {
        return respond_status(head, 503);
    };
    match catalog.set_deadline(body.name, date) {
        None => respond_status(head, 503),
        Some(Err(SetDeadlineError::BadTarget)) => respond_status(head, 400),
        Some(Err(SetDeadlineError::WriteFailed)) => respond_status(head, 500),
        Some(Ok(())) => match catalog.list(projection) {
            None => respond_status(head, 503),
            Some(Ok(dto)) => respond_json(head, &dto),
            Some(Err(e)) => {
                eprintln!("deck listing failed for {e}");
                respond_status(head, 500)
            }
        },
    }
}

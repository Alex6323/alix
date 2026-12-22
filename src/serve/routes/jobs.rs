use super::super::*;

pub(in crate::serve) fn post_import(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let catalog = &state.catalog;
    let jobs = &state.jobs;
    #[derive(Deserialize)]
    struct Body {
        name: String,
        text: String,
        dest: Option<String>,
    }
    let Some(b) = json_body::<Body>(&request_body) else {
        return respond_status(head, 400);
    };
    let Some(Some(dir)) = catalog.resolve_dest(b.dest.clone()) else {
        return respond_status(head, 400);
    };
    let lower_name = b.name.to_ascii_lowercase();
    let text = if lower_name.ends_with(".tsv") {
        match import::tsv_to_deck(&b.text) {
            Ok(t) => t,
            Err(_) => {
                return respond_status(head, 400);
            }
        }
    } else if lower_name.ends_with(".md") {
        b.text
    } else {
        return respond_status(head, 400);
    };
    let place_name = normalize_md_extension(&b.name, &lower_name);
    match jobs.import_deck(dir, place_name, text) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 400),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_generate(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let catalog = &state.catalog;
    let jobs = &state.jobs;
    let ask_cfg = &state.shared.ask_cfg;
    let generate_cfg = &state.shared.generate_cfg;
    #[derive(Deserialize)]
    struct Body {
        url: String,
        guidance: Option<String>,
        dest: Option<String>,
    }
    let body: Option<Body> = json_body::<Body>(&request_body);
    let Some(b) = body.filter(|b| b.url.starts_with("http://") || b.url.starts_with("https://"))
    else {
        return respond_status(head, 400);
    };
    let Some(Some(dest)) = catalog.resolve_dest(b.dest.clone()) else {
        return respond_status(head, 400);
    };
    let guidance = b
        .guidance
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    match jobs.generate_start(b.url, guidance, dest, generate_cfg.clone(), ask_cfg.clone()) {
        None => respond_status(head, 503),
        Some(Started::Conflict) => respond_status(head, 409),
        Some(Started::Dto(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn get_generate(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    match jobs.generate_poll() {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_generate_close(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    match jobs.generate_close() {
        Some(()) => respond_status(head, 200),
        None => respond_status(head, 503),
    }
}

pub(in crate::serve) fn post_share(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let catalog = &state.catalog;
    let jobs = &state.jobs;
    #[derive(Deserialize)]
    struct Body {
        deck: Option<String>,
        #[serde(default)]
        with_sources: bool,
    }
    let body: Option<Body> = json_body::<Body>(&request_body);
    let (deck, with_sources) = body
        .map(|b| (b.deck, b.with_sources))
        .unwrap_or((None, false));
    let path = match deck {
        None => catalog.decks_root(),
        Some(name) => catalog.resolve_path(name).flatten(),
    };
    let Some(path) = path else {
        return respond_status(head, 400);
    };
    match jobs.share_start(path, sources_policy(with_sources)) {
        None => respond_status(head, 503),
        Some(Started::Conflict) => respond_status(head, 409),
        Some(Started::Dto(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn get_share(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    match jobs.share_poll() {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_share_close(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    match jobs.share_close() {
        Some(()) => respond_status(head, 200),
        None => respond_status(head, 503),
    }
}

#[derive(serde::Deserialize)]
struct ShareZipQuery {
    deck: Option<String>,
    with_sources: Option<String>,
}

#[derive(serde::Deserialize)]
struct ReceiveZipQuery {
    dest: Option<String>,
}

pub(in crate::serve) fn get_share_zip(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let catalog = &state.catalog;
    let ShareZipQuery {
        deck: name,
        with_sources,
    } = match query(head) {
        Ok(parameters) => parameters,
        Err(reply) => return reply,
    };
    let with_sources = with_sources.is_some_and(|value| value == "1" || value == "true");
    let path = match &name {
        None => catalog.decks_root(),
        Some(n) => catalog.resolve_path(n.clone()).flatten(),
    };
    let Some(path) = path else {
        return respond_status(head, 400);
    };
    let zipped = tempfile::tempdir().ok().and_then(|tmp| {
        let staged = stage_for_share(&path, &tmp, sources_policy(with_sources)).ok()?;
        let out = tmp.path().join("share.zip");
        share::zip_to(&staged.path, &out).ok()?;
        std::fs::read(&out).ok()
    });
    match zipped {
        Some(bytes) => {
            let stem = name
                .as_deref()
                .map(|n| n.rsplit('/').next().unwrap_or(n))
                .unwrap_or("shared-decks");
            respond_download(bytes, "application/zip", &format!("{stem}.zip"))
        }
        None => respond_status(head, 400),
    }
}

pub(in crate::serve) fn post_receive(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let catalog = &state.catalog;
    let jobs = &state.jobs;
    #[derive(Deserialize)]
    struct Body {
        code: String,
        dest: Option<String>,
    }
    let body: Option<Body> = json_body::<Body>(&request_body);
    let Some(b) = body else {
        return respond_status(head, 400);
    };
    let Some(Some(dest)) = catalog.resolve_dest(b.dest.clone()) else {
        return respond_status(head, 400);
    };
    match jobs.receive_start(b.code, dest) {
        None => respond_status(head, 503),
        Some(Started::Conflict) => respond_status(head, 409),
        Some(Started::Dto(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn get_receive(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    match jobs.receive_poll() {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_receive_close(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    match jobs.receive_close() {
        Some(()) => respond_status(head, 200),
        None => respond_status(head, 503),
    }
}

pub(in crate::serve) fn post_receive_zip(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let catalog = &state.catalog;
    let jobs = &state.jobs;
    let ReceiveZipQuery { dest: dest_name } = match query(head) {
        Ok(parameters) => parameters,
        Err(reply) => return reply,
    };
    let Some(bytes) = request_body.into_bytes() else {
        return respond_status(head, 400);
    };
    let Some(Some(dest)) = catalog.resolve_dest(dest_name) else {
        return respond_status(head, 400);
    };
    match jobs.receive_zip(bytes, dest) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 400),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_exam_generate(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let catalog = &state.catalog;
    let jobs = &state.jobs;
    let ask_cfg = &state.shared.ask_cfg;
    let exam_cfg = &state.shared.exam_cfg;
    #[derive(Deserialize)]
    struct Body {
        deck: String,
        #[serde(default)]
        needs_work_only: bool,
    }
    let Some(body) = json_body::<Body>(&request_body) else {
        return respond_status(head, 400);
    };
    let resolved = catalog
        .resolve_path(body.deck.clone())
        .flatten()
        .zip(catalog.decks_root());
    let Some((path, decks_root)) = resolved else {
        return respond_status(head, 400);
    };
    match jobs.prepare_start(
        body.deck,
        path,
        decks_root,
        body.needs_work_only,
        exam_cfg.clone(),
        ask_cfg.clone(),
    ) {
        None => respond_status(head, 503),
        Some(Started::Conflict) => respond_status(head, 409),
        Some(Started::Dto(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn get_exam_preparing(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    match jobs.prepare_list() {
        None => respond_status(head, 503),
        Some(list) => respond_json(head, &list),
    }
}

pub(in crate::serve) fn post_exam_generate_cancel(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let catalog = &state.catalog;
    let jobs = &state.jobs;
    #[derive(Deserialize)]
    struct Body {
        deck: String,
    }
    let Some(body) = json_body::<Body>(&request_body) else {
        return respond_status(head, 400);
    };
    let Some(path) = catalog.resolve_path(body.deck).flatten() else {
        return respond_status(head, 400);
    };
    match jobs.prepare_cancel(path) {
        None => respond_status(head, 503),
        Some(list) => respond_json(head, &list),
    }
}

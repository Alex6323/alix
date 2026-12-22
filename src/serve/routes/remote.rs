use super::super::*;

pub(in crate::serve) fn post_remote_ask(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    let ask_cfg = &state.shared.ask_cfg;
    let Some(bytes) = request_body.into_bytes() else {
        return respond_status(head, 400);
    };
    let Ok(req) = serde_json::from_slice::<RemoteAskReq>(&bytes) else {
        return respond_status(head, 400);
    };
    if req.question.trim().is_empty()
        || (req.card.front.trim().is_empty() && req.card.back.iter().all(|l| l.trim().is_empty()))
    {
        return respond_status(head, 400);
    }
    match jobs.remote_ask(req, ask_cfg.clone()) {
        None => respond_status(head, 503),
        Some(Started::Conflict) => respond_status(head, 409),
        Some(Started::Dto(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn get_remote_ask(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    match jobs.remote_ask_poll() {
        Some(dto) => respond_json(head, &dto),
        None => respond_status(head, 503),
    }
}

pub(in crate::serve) fn post_remote_ask_draft(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    let ask_cfg = &state.shared.ask_cfg;
    let audience = state.shared.audience;
    if audience == Audience::Kids {
        return respond_status(head, 403);
    }
    let Some(bytes) = request_body.into_bytes() else {
        return respond_status(head, 400);
    };
    let Ok(req) = serde_json::from_slice::<RemoteDraftReq>(&bytes) else {
        return respond_status(head, 400);
    };
    if req.history.is_empty() {
        return respond_status(head, 400);
    }
    match jobs.remote_draft(req, ask_cfg.clone()) {
        None => respond_status(head, 503),
        Some(Started::Conflict) => respond_status(head, 409),
        Some(Started::Dto(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_remote_ask_note(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    let ask_cfg = &state.shared.ask_cfg;
    let Some(bytes) = request_body.into_bytes() else {
        return respond_status(head, 400);
    };
    let Ok(req) = serde_json::from_slice::<RemoteNoteReq>(&bytes) else {
        return respond_status(head, 400);
    };
    if req.history.is_empty() {
        return respond_status(head, 400);
    }
    match jobs.remote_note(req, ask_cfg.clone()) {
        None => respond_status(head, 503),
        Some(Started::Conflict) => respond_status(head, 409),
        Some(Started::Dto(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_remote_ask_card(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    let audience = state.shared.audience;
    if audience == Audience::Kids {
        return respond_status(head, 403);
    }
    let Some(bytes) = request_body.into_bytes() else {
        return respond_status(head, 400);
    };
    let Ok(req) = serde_json::from_slice::<RemoteCreateCardReq>(&bytes) else {
        return respond_status(head, 400);
    };
    match jobs.remote_create_card(req) {
        None => respond_status(head, 503),
        Some(RemoteCreateOutcome::Missing) => respond_status(head, 404),
        Some(RemoteCreateOutcome::UnknownCard(error)) => respond_error(head, 400, &error),
        Some(RemoteCreateOutcome::Invalid) => respond_status(head, 422),
        Some(RemoteCreateOutcome::MintFailed) => respond_status(head, 500),
        Some(RemoteCreateOutcome::Ok(resp)) => respond_json(head, &resp),
    }
}

// The requires-lock is the browser's own truth and is deliberately
// skipped here.
pub(in crate::serve) fn post_remote_exam_start(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let catalog = &state.catalog;
    let jobs = &state.jobs;
    let ask_cfg = &state.shared.ask_cfg;
    let exam_cfg = &state.shared.exam_cfg;
    let Some(bytes) = request_body.into_bytes() else {
        return respond_status(head, 400);
    };
    #[derive(Deserialize)]
    struct Body {
        deck: String,
        #[serde(default)]
        cards: Option<Vec<String>>,
        #[serde(default)]
        ideas: Option<crate::exam_ideas::IdeasDocument>,
    }
    let Ok(body) = serde_json::from_slice::<Body>(&bytes) else {
        return respond_status(head, 400);
    };
    let Some(path) = catalog.resolve_path(body.deck.clone()).flatten() else {
        return respond_status(head, 400);
    };
    match jobs.remote_exam_start(
        body.deck,
        path,
        body.cards,
        body.ideas,
        exam_cfg.clone(),
        ask_cfg.clone(),
    ) {
        None => respond_status(head, 503),
        Some(RemoteStartReply::Conflict) => respond_status(head, 409),
        Some(RemoteStartReply::CannotReplace) => respond_status(head, 500),
        Some(RemoteStartReply::Dto(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn get_remote_exam(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    match jobs.remote_exam_poll() {
        Some(dto) => respond_json(head, &dto),
        None => respond_status(head, 503),
    }
}

#[derive(serde::Deserialize)]
struct CarriedQuery {
    sitting: Option<String>,
}

pub(in crate::serve) fn get_remote_exam_carried(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    let sitting = match query::<CarriedQuery>(head) {
        Ok(CarriedQuery {
            sitting: Some(sitting),
        }) => sitting,
        Ok(CarriedQuery { sitting: None }) => return respond_status(head, 400),
        Err(reply) => return reply,
    };
    match jobs.remote_exam_carried(sitting) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 404),
        Some(Some(reply)) => respond_json(head, &reply),
    }
}

pub(in crate::serve) fn post_remote_exam_close(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    #[derive(Deserialize)]
    struct Body {
        sitting: String,
    }
    let Some(body) = request_body
        .into_bytes()
        .and_then(|bytes| serde_json::from_slice::<Body>(&bytes).ok())
    else {
        return respond_status(head, 400);
    };
    match jobs.remote_exam_close(body.sitting) {
        None => respond_status(head, 503),
        Some(RemoteCloseReply::Done) => respond_status(head, 200),
        Some(RemoteCloseReply::CannotRemove) => respond_status(head, 500),
    }
}

pub(in crate::serve) fn post_remote_exam_grading(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let catalog = &state.catalog;
    let jobs = &state.jobs;
    let ask_cfg = &state.shared.ask_cfg;
    let exam_cfg = &state.shared.exam_cfg;
    let Some(carried) = request_body
        .into_bytes()
        .and_then(|bytes| grading_request(&head.path, &bytes))
    else {
        return respond_status(head, 400);
    };
    let deck = match &carried {
        GradingRequest::Grade(grade) => &grade.deck,
        GradingRequest::Remediate(remediation) => &remediation.deck,
    };
    let exam_cfg = grading_exam_config(catalog, exam_cfg, deck);
    match jobs.remote_grading_submit(carried, exam_cfg, ask_cfg.clone()) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(reply)) => respond_json(head, &reply),
    }
}

pub(in crate::serve) fn get_remote_exam_grading(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    match jobs.remote_grading_poll() {
        Some(reply) => respond_json(head, &reply),
        None => respond_status(head, 503),
    }
}

pub(in crate::serve) fn post_remote_exam_grading_close(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    #[derive(Deserialize)]
    struct Body {
        sitting: String,
    }
    let Some(body) = request_body
        .into_bytes()
        .and_then(|bytes| serde_json::from_slice::<Body>(&bytes).ok())
    else {
        return respond_status(head, 400);
    };
    match jobs.remote_grading_close(body.sitting) {
        Some(()) => respond_status(head, 200),
        None => respond_status(head, 503),
    }
}

// No dest, no destination-collision check: this returns the
// deck text, it never places a file (both are the phone's job).
pub(in crate::serve) fn post_remote_generate(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    let ask_cfg = &state.shared.ask_cfg;
    let generate_cfg = &state.shared.generate_cfg;
    let Some(bytes) = request_body.into_bytes() else {
        return respond_status(head, 400);
    };
    #[derive(Deserialize)]
    struct Body {
        url: String,
        guidance: Option<String>,
    }
    let Ok(body) = serde_json::from_slice::<Body>(&bytes) else {
        return respond_status(head, 400);
    };
    if !(body.url.starts_with("http://") || body.url.starts_with("https://")) {
        return respond_status(head, 400);
    }
    let guidance = body
        .guidance
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    match jobs.remote_generate_start(body.url, guidance, generate_cfg.clone(), ask_cfg.clone()) {
        None => respond_status(head, 503),
        Some(Started::Conflict) => respond_status(head, 409),
        Some(Started::Dto(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn get_remote_generate(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    match jobs.remote_generate_poll() {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_remote_generate_close(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let jobs = &state.jobs;
    match jobs.remote_generate_close() {
        Some(()) => respond_status(head, 200),
        None => respond_status(head, 503),
    }
}

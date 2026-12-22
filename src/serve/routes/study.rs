use super::super::*;

pub(in crate::serve) fn get_state(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    match study.state() {
        Some(SessionSnapshot::Browse(dto)) => respond_json(head, &dto),
        Some(SessionSnapshot::Review(dto)) => respond_json(head, &dto),
        None => respond_status(head, 503),
    }
}

pub(in crate::serve) fn post_deselect(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    match study.deselect() {
        None => respond_status(head, 503),
        Some(Transition::Done(dto)) => respond_json(head, &dto),
        Some(Transition::Rejected) | Some(Transition::FlushFailed) => respond_status(head, 500),
    }
}

pub(in crate::serve) fn post_grade(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    match read_grade(&request_body) {
        Some(grade) => match study.grade(grade, expected) {
            None => respond_status(head, 503),
            Some(None) => respond_status(head, 409),
            Some(Some(dto)) => respond_json(head, &dto),
        },
        None => respond_status(head, 400),
    }
}

pub(in crate::serve) fn post_skip(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    match study.skip(expected) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_introduce(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    match study.introduce(expected) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_check(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    #[derive(Deserialize)]
    struct Body {
        lines: Vec<String>,
    }
    let body: Option<Body> = json_body::<Body>(&request_body);
    let Some(body) = body else {
        return respond_status(head, 400);
    };
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    match study.check(body.lines, expected) {
        None => respond_status(head, 503),
        Some(Feedback::NoSession) => respond_status(head, 409),
        Some(Feedback::Bad) => respond_status(head, 400),
        Some(Feedback::Ok(f)) => respond_json(head, &f),
    }
}

pub(in crate::serve) fn post_choose(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    #[derive(Deserialize)]
    struct Body {
        index: Option<usize>,
        indices: Option<Vec<usize>>,
        card: String,
    }
    match json_body::<Body>(&request_body) {
        None => respond_status(head, 400),
        // Exactly one submission shape: `index` grades a single
        // pick, `indices` a select-all; both or neither is a bad
        // body, and the cross-shape pair 400s in the lib.
        Some(b) => match (b.index, b.indices) {
            (Some(index), None) => match study.choose(index, b.card, expected) {
                None => respond_status(head, 503),
                Some(Feedback::NoSession) => respond_status(head, 409),
                Some(Feedback::Bad) => respond_status(head, 400),
                Some(Feedback::Ok(f)) => respond_json(head, &f),
            },
            (None, Some(indices)) => match study.choose_multi(indices, b.card, expected) {
                None => respond_status(head, 503),
                Some(Feedback::NoSession) => respond_status(head, 409),
                Some(Feedback::Bad) => respond_status(head, 400),
                Some(Feedback::Ok(f)) => respond_json(head, &f),
            },
            _ => respond_status(head, 400),
        },
    }
}

pub(in crate::serve) fn post_hint(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    #[derive(Deserialize)]
    struct Body {
        card: String,
    }
    match json_body::<Body>(&request_body) {
        None => respond_status(head, 400),
        Some(body) => match study.open_hint(body.card, expected) {
            None => respond_status(head, 503),
            Some(false) => respond_status(head, 409),
            Some(true) => respond_status(head, 204),
        },
    }
}

pub(in crate::serve) fn post_confidence(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    #[derive(Deserialize)]
    struct Body {
        card: String,
        confidence: crate::store::Confidence,
    }
    match json_body::<Body>(&request_body) {
        None => respond_status(head, 400),
        Some(body) => match study.mark_confidence(body.card, body.confidence, expected) {
            None => respond_status(head, 503),
            Some(false) => respond_status(head, 409),
            Some(true) => respond_status(head, 204),
        },
    }
}

pub(in crate::serve) fn post_remove(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    match study.remove(expected) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_restart(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    match study.restart(expected) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_ask(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let ask_cfg = &state.shared.ask_cfg;
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    #[derive(Deserialize)]
    struct Body {
        question: String,
    }
    let body: Option<Body> = json_body::<Body>(&request_body);
    let action = body
        .map(|b| b.question)
        .filter(|q| !q.trim().is_empty())
        .map(AskAction::Question);
    match study.ask_start(action, ask_cfg.clone(), expected) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_ask_note(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let ask_cfg = &state.shared.ask_cfg;
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    match study.ask_start(Some(AskAction::Condense), ask_cfg.clone(), expected) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_ask_card_draft(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let ask_cfg = &state.shared.ask_cfg;
    let audience = state.shared.audience;
    if audience == Audience::Kids {
        return respond_status(head, 403);
    }
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    match study.ask_start(Some(AskAction::DraftCard), ask_cfg.clone(), expected) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_ask_card_create(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let audience = state.shared.audience;
    if audience == Audience::Kids {
        return respond_status(head, 403);
    }
    let Some(req) = json_body::<CreateCardReq>(&request_body) else {
        return respond_status(head, 400);
    };
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    match study.ask_create(req, expected) {
        None => respond_status(head, 503),
        Some(CreateOutcome::NoSession) => respond_status(head, 409),
        Some(CreateOutcome::Forbidden) => respond_status(head, 403),
        Some(CreateOutcome::Invalid) => respond_status(head, 422),
        Some(CreateOutcome::MintFailed) => respond_status(head, 500),
        Some(CreateOutcome::Ok(resp)) => respond_json(head, &resp),
    }
}

pub(in crate::serve) fn get_ask(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    match study.ask_poll() {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_exam_start(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let catalog = &state.catalog;
    let ask_cfg = &state.shared.ask_cfg;
    #[derive(Deserialize)]
    struct Body {
        deck: String,
    }
    let Some(body) = json_body::<Body>(&request_body) else {
        return respond_status(head, 400);
    };
    // A bare name duplicated across containers must 400, not
    // guess: this endpoint gates progression on the result.
    let resolved = catalog
        .resolve_path(body.deck.clone())
        .flatten()
        .zip(catalog.decks_root());
    let Some((path, decks_root)) = resolved else {
        return respond_status(head, 400);
    };
    match study.exam_start(path, decks_root, ask_cfg.clone()) {
        None => respond_status(head, 503),
        Some(Transition::Done(dto)) => respond_json(head, &dto),
        Some(Transition::Rejected) => respond_status(head, 409),
        Some(Transition::FlushFailed) => respond_status(head, 500),
    }
}

pub(in crate::serve) fn get_exam(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    match study.exam_poll() {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_exam_answer(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    #[derive(Deserialize)]
    struct Body {
        text: String,
        goto: Option<usize>,
    }
    let body: Option<Body> = json_body::<Body>(&request_body);
    let (text, goto) = match body {
        Some(b) => (b.text, b.goto),
        None => (String::new(), None),
    };
    match study.exam_answer(text, goto) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_exam_grade(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    #[derive(Deserialize)]
    struct Body {
        text: String,
    }
    let body: Option<Body> = json_body::<Body>(&request_body);
    let text = body.map(|b| b.text).unwrap_or_default();
    match study.exam_grade(text) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_exam_remediate(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    match study.exam_remediate() {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_exam_close(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    match study.exam_close() {
        None => respond_status(head, 503),
        Some(Transition::Done(dto)) => respond_json(head, &dto),
        Some(Transition::Rejected) | Some(Transition::FlushFailed) => respond_status(head, 500),
    }
}

pub(in crate::serve) fn post_augment_open(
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
    let Some(decks_root) = catalog.decks_root() else {
        return respond_status(head, 503);
    };
    let (files, workspace_dir) = match resolved {
        Resolved::One(p) => (vec![p], None),
        Resolved::Many { dir, files } => (files, Some(dir)),
        _ => {
            return respond_status(head, 400);
        }
    };
    match study.augment_open(body.deck, files, workspace_dir, decks_root) {
        None => respond_status(head, 503),
        Some(Transition::Rejected) => respond_status(head, 409),
        Some(Transition::FlushFailed) => respond_status(head, 500),
        Some(Transition::Done(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_augment_generate(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let ask_cfg = &state.shared.ask_cfg;
    let ai_cfg = &state.shared.ai_cfg;
    #[derive(Deserialize)]
    struct TargetBody {
        target: String,
        with: Option<String>,
    }
    #[derive(Deserialize)]
    struct Body {
        targets: Vec<TargetBody>,
    }
    let body: Option<Body> = json_body::<Body>(&request_body);
    let targets = body.map(|b| {
        b.targets
            .into_iter()
            .map(|t| {
                let guidance = t
                    .with
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                (t.target, guidance)
            })
            .collect()
    });
    match study.augment_generate(targets, ai_cfg.clone(), ask_cfg.clone()) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn get_augment(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let ask_cfg = &state.shared.ask_cfg;
    let ai_cfg = &state.shared.ai_cfg;
    match study.augment_poll(ai_cfg.clone(), ask_cfg.clone()) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_augment_remove(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let ask_cfg = &state.shared.ask_cfg;
    let ai_cfg = &state.shared.ai_cfg;
    #[derive(Deserialize)]
    struct Body {
        target: String,
        topology: Option<String>,
    }
    let body: Option<Body> = json_body::<Body>(&request_body);
    let Some(b) = body else {
        return match study.augment_poll(ai_cfg.clone(), ask_cfg.clone()) {
            None => respond_status(head, 503),
            Some(None) => respond_status(head, 409),
            Some(Some(dto)) => respond_json(head, &dto),
        };
    };
    match study.augment_remove(b.target, b.topology) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_augment_close(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    match study.augment_close() {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(Transition::Done(dto))) => respond_json(head, &dto),
        Some(Some(Transition::Rejected)) | Some(Some(Transition::FlushFailed)) => {
            respond_status(head, 500)
        }
    }
}

pub(in crate::serve) fn get_trace(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    match study.trace_poll() {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_trace_predict(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    #[derive(Deserialize)]
    struct Body {
        text: String,
    }
    let body: Option<Body> = json_body::<Body>(&request_body);
    let Some(b) = body else {
        return match study.trace_poll() {
            None => respond_status(head, 503),
            Some(None) => respond_status(head, 409),
            Some(Some(dto)) => respond_json(head, &dto),
        };
    };
    match study.trace_predict(b.text) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_trace_grade(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let self_delta = read_delta(&request_body);
    match study.trace_grade(self_delta) {
        None => respond_status(head, 503),
        Some(TraceSessionGradeReply::NoSession) => respond_status(head, 409),
        Some(TraceSessionGradeReply::NoDelta) => respond_status(head, 400),
        Some(TraceSessionGradeReply::Dto(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_trace_restart(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    match study.trace_restart() {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_trace_ask(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let ask_cfg = &state.shared.ask_cfg;
    #[derive(Deserialize)]
    struct Body {
        question: String,
    }
    let body: Option<Body> = json_body::<Body>(&request_body);
    let question = body.map(|b| b.question).filter(|q| !q.trim().is_empty());
    match study.trace_ask(TraceSessionAskAction::Question(question), ask_cfg.clone()) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_trace_ask_note(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let ask_cfg = &state.shared.ask_cfg;
    match study.trace_ask(TraceSessionAskAction::Note, ask_cfg.clone()) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn get_trace_ask(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    match study.trace_ask_poll() {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_trace_leave(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    match study.trace_leave() {
        None => respond_status(head, 503),
        Some(Transition::Done(dto)) => respond_json(head, &dto),
        Some(Transition::Rejected) | Some(Transition::FlushFailed) => respond_status(head, 500),
    }
}

pub(in crate::serve) fn post_walk(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let catalog = &state.catalog;
    #[derive(Deserialize)]
    struct Body {
        deck: String,
        #[serde(default)]
        cram: bool,
    }
    let opened = json_body::<Body>(&request_body).and_then(|body| {
        catalog
            .resolve_path(body.deck)
            .flatten()
            .map(|path| (path, body.cram))
    });
    let Some((path, cram)) = opened else {
        return respond_status(head, 400);
    };
    match study.walk_open(path.clone(), cram) {
        None => respond_status(head, 503),
        Some(Transition::Rejected) => respond_status(head, 400),
        Some(Transition::FlushFailed) => respond_status(head, 500),
        Some(Transition::Done(dto)) => {
            catalog.record_recent(vec![path]);
            respond_json(head, &dto)
        }
    }
}

pub(in crate::serve) fn post_tutorial(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let audience = state.shared.audience;
    if audience == Audience::Kids {
        return respond_status(head, 403);
    }
    match study.tutorial_open() {
        None | Some(TutorialOpened::NoBase) => respond_status(head, 503),
        Some(TutorialOpened::Failed(e)) => {
            respond_failure(head, 500, &e, "the tutorial could not be opened")
        }
        Some(TutorialOpened::Opened(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn get_walk(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    match study.walk_poll() {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_walk_choose(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    #[derive(Deserialize)]
    struct Body {
        index: Option<usize>,
        indices: Option<Vec<usize>>,
    }
    let choice = match json_body::<Body>(&request_body).map(|b| (b.index, b.indices)) {
        Some((Some(index), None)) => WalkChoice::Single(index),
        Some((None, Some(indices))) => WalkChoice::Multiple(indices),
        _ => {
            return respond_status(head, 400);
        }
    };
    match study.walk_choose(choice, expected) {
        None => respond_status(head, 503),
        Some(Feedback::NoSession) => respond_status(head, 409),
        Some(Feedback::Bad) => respond_status(head, 400),
        Some(Feedback::Ok(WalkChoiceFeedback::Single(f))) => respond_json(head, &f),
        Some(Feedback::Ok(WalkChoiceFeedback::Multiple(f))) => respond_json(head, &f),
    }
}

pub(in crate::serve) fn post_walk_reveal(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    match study.walk_reveal(expected) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_walk_grade(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    let Some(grade) = read_grade(&request_body) else {
        return respond_status(head, 400);
    };
    match study.walk_grade(grade, expected) {
        None => respond_status(head, 503),
        Some(Feedback::NoSession) => respond_status(head, 409),
        Some(Feedback::Bad) => respond_status(head, 400),
        Some(Feedback::Ok(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_walk_hint(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    #[derive(Deserialize)]
    struct Body {
        card: String,
    }
    match json_body::<Body>(&request_body) {
        None => respond_status(head, 400),
        Some(body) => match study.walk_hint(body.card, expected) {
            None => respond_status(head, 503),
            Some(false) => respond_status(head, 409),
            Some(true) => respond_status(head, 204),
        },
    }
}

pub(in crate::serve) fn post_walk_restart(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let Some(expected) = echoed_revision(head) else {
        return respond_status(head, 400);
    };
    match study.walk_restart(expected) {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_walk_leave(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    match study.walk_leave() {
        None => respond_status(head, 503),
        Some(Transition::Done(dto)) => respond_json(head, &dto),
        Some(Transition::Rejected) | Some(Transition::FlushFailed) => respond_status(head, 500),
    }
}

pub(in crate::serve) fn post_walk_ask(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let ask_cfg = &state.shared.ask_cfg;
    #[derive(Deserialize)]
    struct Body {
        question: String,
    }
    let action = json_body::<Body>(&request_body)
        .map(|b| b.question)
        .filter(|q| !q.trim().is_empty())
        .map(AskAction::Question);
    match study.walk_ask(action, false, ask_cfg.clone()) {
        None => respond_status(head, 503),
        Some(WalkAskOutcome::NoSession) => respond_status(head, 409),
        Some(WalkAskOutcome::Forbidden) => respond_status(head, 403),
        Some(WalkAskOutcome::Ok(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_walk_ask_note(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let ask_cfg = &state.shared.ask_cfg;
    match study.walk_ask(Some(AskAction::Condense), true, ask_cfg.clone()) {
        None => respond_status(head, 503),
        Some(WalkAskOutcome::NoSession) => respond_status(head, 409),
        Some(WalkAskOutcome::Forbidden) => respond_status(head, 403),
        Some(WalkAskOutcome::Ok(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_walk_ask_card_draft(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let ask_cfg = &state.shared.ask_cfg;
    let audience = state.shared.audience;
    if audience == Audience::Kids {
        return respond_status(head, 403);
    }
    match study.walk_ask(Some(AskAction::DraftCard), true, ask_cfg.clone()) {
        None => respond_status(head, 503),
        Some(WalkAskOutcome::NoSession) => respond_status(head, 409),
        Some(WalkAskOutcome::Forbidden) => respond_status(head, 403),
        Some(WalkAskOutcome::Ok(dto)) => respond_json(head, &dto),
    }
}

pub(in crate::serve) fn post_walk_ask_card_create(
    state: &AppState,
    head: &RequestHead,
    request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let audience = state.shared.audience;
    if audience == Audience::Kids {
        return respond_status(head, 403);
    }
    let Some(req) = json_body::<CreateCardReq>(&request_body) else {
        return respond_status(head, 400);
    };
    match study.walk_ask_create(req) {
        None => respond_status(head, 503),
        Some(CreateOutcome::NoSession) => respond_status(head, 409),
        Some(CreateOutcome::Forbidden) => respond_status(head, 403),
        Some(CreateOutcome::Invalid) => respond_status(head, 422),
        Some(CreateOutcome::MintFailed) => respond_status(head, 500),
        Some(CreateOutcome::Ok(resp)) => respond_json(head, &resp),
    }
}

pub(in crate::serve) fn get_walk_ask(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    match study.walk_ask_poll() {
        None => respond_status(head, 503),
        Some(None) => respond_status(head, 409),
        Some(Some(dto)) => respond_json(head, &dto),
    }
}

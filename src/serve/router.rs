use std::{
    any::Any,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use axum::{
    body::Body,
    extract::{Request, State},
    http::{HeaderValue, Method, header},
    middleware::{self, Next},
    response::Response,
};

use super::{
    routes::{assets, catalog, jobs, remote, study, sync},
    *,
};

#[derive(Clone)]
pub(super) struct AppState {
    pub(super) study: StudyHandle,
    pub(super) catalog: CatalogHandle,
    pub(super) jobs: JobsHandle,
    pub(super) failure: OwnerFailure,
    pub(super) shared: Arc<Shared>,
    pub(super) panics: Arc<FirstPanic>,
    #[cfg(test)]
    pub(super) gate: Option<Arc<tests::TestGate>>,
}

pub(super) struct Shared {
    pub(super) audience: Audience,
    pub(super) auth: String,
    pub(super) profile: String,
    pub(super) pair: PairInfo,
    pub(super) keys: ReviewKeys,
    pub(super) picker_keys: PickerKeysDto,
    pub(super) browse_keys: BrowseKeys,
    pub(super) ask_info: AskInfoDto,
    pub(super) ask_cfg: crate::config::AskConfig,
    pub(super) ai_cfg: AiConfig,
    pub(super) generate_cfg: GenerateDeckConfig,
    pub(super) exam_cfg: ExamConfig,
    pub(super) config_files: Vec<PathBuf>,
    pub(super) log_path: Option<PathBuf>,
    pub(super) report_root: PathBuf,
    pub(super) started_at: Instant,
}

#[derive(Default)]
pub(super) struct FirstPanic(Mutex<Option<Box<dyn Any + Send>>>);

impl FirstPanic {
    fn keep(&self, payload: Box<dyn Any + Send>) {
        let mut first = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if first.is_none() {
            *first = Some(payload);
        }
    }

    pub(super) fn take(&self) -> Option<Box<dyn Any + Send>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteMethod {
    Get,
    StateChangingGet,
    Post,
}

impl RouteMethod {
    fn filter(self) -> axum::routing::MethodFilter {
        match self {
            RouteMethod::Get | RouteMethod::StateChangingGet => axum::routing::MethodFilter::GET,
            RouteMethod::Post => axum::routing::MethodFilter::POST,
        }
    }

    fn allowed(self) -> &'static [&'static str] {
        match self {
            RouteMethod::Get => &["GET", "HEAD"],
            RouteMethod::StateChangingGet => &["GET"],
            RouteMethod::Post => &["POST"],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyCap {
    Unread,
    Capped(usize),
}

pub(super) enum Handler {
    Runtime(fn(&AppState, &RequestHead) -> Reply),
    Blocking(fn(&AppState, &RequestHead, CappedBody) -> Reply),
    SyncPush {
        headers: fn(&AppState, &RequestHead) -> Result<sync::SyncPushHeaders, Reply>,
        body: fn(&AppState, &RequestHead, sync::SyncPushHeaders, CappedBody) -> Reply,
    },
}

pub struct Route {
    pub method: RouteMethod,
    pub path: &'static str,
    pub body: BodyCap,
    pub(super) handler: Handler,
}

pub(super) fn router(state: AppState) -> axum::Router {
    let mut paths: Vec<&'static str> = Vec::new();
    for route in ROUTES {
        if !paths.contains(&route.path) {
            paths.push(route.path);
        }
    }
    let mut routed = axum::Router::new();
    for path in paths {
        let allow = allow_header(path);
        let refusal = allow.clone();
        let mut methods = axum::routing::MethodRouter::new()
            .fallback(move |request: Request| wrong_method(refusal, request));
        for route in ROUTES.iter().filter(|route| route.path == path) {
            let allow = allow.clone();
            methods = methods.on(
                route.method.filter(),
                move |State(state): State<AppState>, request: Request| {
                    answer(state, route, allow, request)
                },
            );
        }
        routed = routed.route(path, methods);
    }
    let routed = routed.fallback(not_found).with_state(state.clone());
    axum::Router::new()
        .fallback_service(routed)
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .layer(middleware::map_request(discard_unread_bodies))
        .with_state(state)
}

async fn discard_unread_bodies(request: Request) -> Request {
    request.map(DiscardOnDrop::wrap)
}

struct RequestTiming {
    popped: Instant,
    since_start: Duration,
}

impl Drop for RequestTiming {
    fn drop(&mut self) {
        crate::log::emit(
            crate::log::Target::Http,
            format_args!(
                "at={}ms took={}ms",
                self.since_start.as_millis(),
                self.popped.elapsed().as_millis(),
            ),
        );
    }
}

async fn guard(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    let head = RequestHead::from_request(&request);
    if state.failure.tripped() {
        return respond_status(&head, 503).into_response();
    }
    let _timing = crate::log::enabled(crate::log::Target::Http).then(|| RequestTiming {
        popped: Instant::now(),
        since_start: state.shared.started_at.elapsed(),
    });
    if head.path.starts_with("/api/") && !is_same_origin(head.header("Origin"), head.header("Host"))
    {
        return respond_json_status(
            &head,
            403,
            &RefusalDto {
                error: "foreign origin",
            },
        )
        .into_response();
    }
    if !is_authorized(
        &head.path,
        head.header("Authorization"),
        query::<TokenQuery>(&head)
            .ok()
            .and_then(|parameters| parameters.token)
            .as_deref(),
        &state.shared.auth,
    ) {
        return respond_status(&head, 401).into_response();
    }
    request.extensions_mut().insert(head);
    next.run(request).await
}

fn take_head(request: &mut Request) -> RequestHead {
    request
        .extensions_mut()
        .remove::<RequestHead>()
        .unwrap_or_else(|| RequestHead::from_request(request))
}

async fn not_found(mut request: Request) -> Response {
    respond_status(&take_head(&mut request), 404).into_response()
}

fn allow_header(path: &str) -> HeaderValue {
    let allowed: Vec<&str> = ROUTES
        .iter()
        .filter(|route| route.path == path)
        .flat_map(|route| route.method.allowed().iter().copied())
        .collect();
    HeaderValue::from_str(&allowed.join(",")).unwrap_or_else(|_| HeaderValue::from_static(""))
}

async fn wrong_method(allow: HeaderValue, mut request: Request) -> Response {
    let mut response = respond_status(&take_head(&mut request), 405).into_response();
    response.headers_mut().insert(header::ALLOW, allow);
    response
}

async fn answer(
    state: AppState,
    route: &'static Route,
    allow: HeaderValue,
    request: Request,
) -> Response {
    if route.method == RouteMethod::StateChangingGet && request.method() == Method::HEAD {
        return wrong_method(allow, request).await;
    }
    dispatch(state, route, request).await
}

async fn dispatch(state: AppState, route: &'static Route, mut request: Request) -> Response {
    let head = take_head(&mut request);
    #[cfg(test)]
    let _ended = state
        .gate
        .clone()
        .map(|gate| tests::RequestEnd::new(gate, format!("{} {}", head.method, head.path)));
    let request_body = request.into_body();
    let reply = match route.handler {
        Handler::Runtime(handle) => handle(&state, &head),
        Handler::Blocking(handle) => {
            let request_body = read_body(route.body, request_body).await;
            if let Some(status) = request_body.refusal_status() {
                return respond_status(&head, status).into_response();
            }
            blocking(&state, &head, move |state, head| {
                handle(state, head, request_body)
            })
            .await
            .unwrap_or_else(|| respond_status(&head, 500))
        }
        Handler::SyncPush { headers, body } => match blocking(&state, &head, headers).await {
            None => respond_status(&head, 500),
            Some(Err(reply)) => reply,
            Some(Ok(checked)) => {
                let request_body = read_body(route.body, request_body).await;
                if let Some(status) = request_body.refusal_status() {
                    return respond_status(&head, status).into_response();
                }
                blocking(&state, &head, move |state, head| {
                    body(state, head, checked, request_body)
                })
                .await
                .unwrap_or_else(|| respond_status(&head, 500))
            }
        },
    };
    reply.into_response()
}

async fn read_body(cap: BodyCap, body: Body) -> CappedBody {
    match cap {
        BodyCap::Unread => CappedBody::Unread,
        BodyCap::Capped(cap) => collect_capped(body, cap).await,
    }
}

async fn blocking<T: Send + 'static>(
    state: &AppState,
    head: &RequestHead,
    handle: impl FnOnce(&AppState, &RequestHead) -> T + Send + 'static,
) -> Option<T> {
    let owned_state = state.clone();
    let owned_head = head.clone();
    run_to_completion(state, move || {
        #[cfg(test)]
        let key = format!("{} {}", owned_head.method, owned_head.path);
        #[cfg(test)]
        owned_state.park(&key);
        let value = handle(&owned_state, &owned_head);
        #[cfg(test)]
        owned_state.finished(&key);
        value
    })
    .await
}

pub(super) async fn run_to_completion<T: Send + 'static>(
    state: &AppState,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let panics = Arc::clone(&state.panics);
    tokio::task::spawn_blocking(move || {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
            .map_err(|payload| panics.keep(payload))
            .ok()
    })
    .await
    .ok()
    .flatten()
}

pub const ROUTES: &[Route] = &[
    Route {
        method: RouteMethod::Get,
        path: "/review.css",
        body: BodyCap::Unread,
        handler: Handler::Runtime(assets::get_web_asset),
    },
    Route {
        method: RouteMethod::Get,
        path: "/review.js",
        body: BodyCap::Unread,
        handler: Handler::Runtime(assets::get_web_asset),
    },
    Route {
        method: RouteMethod::Get,
        path: "/kids.css",
        body: BodyCap::Unread,
        handler: Handler::Runtime(assets::get_web_asset),
    },
    Route {
        method: RouteMethod::Get,
        path: "/kids.js",
        body: BodyCap::Unread,
        handler: Handler::Runtime(assets::get_web_asset),
    },
    Route {
        method: RouteMethod::Get,
        path: "/",
        body: BodyCap::Unread,
        handler: Handler::Runtime(assets::get_page),
    },
    Route {
        method: RouteMethod::Get,
        path: "/theme.css",
        body: BodyCap::Unread,
        handler: Handler::Runtime(assets::get_theme_css),
    },
    Route {
        method: RouteMethod::Get,
        path: "/theme.js",
        body: BodyCap::Unread,
        handler: Handler::Runtime(assets::get_theme_js),
    },
    Route {
        method: RouteMethod::Get,
        path: "/fonts/{*rest}",
        body: BodyCap::Unread,
        handler: Handler::Runtime(assets::get_fonts),
    },
    Route {
        method: RouteMethod::Get,
        path: "/alix-logo.js",
        body: BodyCap::Unread,
        handler: Handler::Runtime(assets::get_alix_logo_js),
    },
    Route {
        method: RouteMethod::Get,
        path: "/api/keys",
        body: BodyCap::Unread,
        handler: Handler::Blocking(catalog::get_keys),
    },
    Route {
        method: RouteMethod::Get,
        path: "/health",
        body: BodyCap::Unread,
        handler: Handler::Runtime(sync::get_health),
    },
    Route {
        method: RouteMethod::StateChangingGet,
        path: "/api/version",
        body: BodyCap::Unread,
        handler: Handler::Blocking(sync::get_version),
    },
    Route {
        method: RouteMethod::Get,
        path: "/api/bug-report",
        body: BodyCap::Unread,
        handler: Handler::Blocking(catalog::get_bug_report),
    },
    Route {
        method: RouteMethod::Get,
        path: "/api/pair",
        body: BodyCap::Unread,
        handler: Handler::Blocking(catalog::get_pair),
    },
    Route {
        method: RouteMethod::Get,
        path: "/api/browse-keys",
        body: BodyCap::Unread,
        handler: Handler::Blocking(catalog::get_browse_keys),
    },
    Route {
        method: RouteMethod::Get,
        path: "/api/picker-keys",
        body: BodyCap::Unread,
        handler: Handler::Blocking(catalog::get_picker_keys),
    },
    Route {
        method: RouteMethod::Get,
        path: "/api/ask-info",
        body: BodyCap::Unread,
        handler: Handler::Blocking(catalog::get_ask_info),
    },
    Route {
        method: RouteMethod::Get,
        path: "/api/doctor",
        body: BodyCap::Unread,
        handler: Handler::Blocking(catalog::get_doctor),
    },
    Route {
        method: RouteMethod::StateChangingGet,
        path: "/api/sync/entries",
        body: BodyCap::Unread,
        handler: Handler::Blocking(sync::get_sync_entries),
    },
    Route {
        method: RouteMethod::StateChangingGet,
        path: "/api/sync/pull",
        body: BodyCap::Unread,
        handler: Handler::Blocking(sync::get_sync_pull),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/sync/push",
        body: BodyCap::Capped(SYNC_PUSH_BODY_CAP),
        handler: Handler::SyncPush {
            headers: sync::post_sync_push_headers,
            body: sync::post_sync_push,
        },
    },
    Route {
        method: RouteMethod::StateChangingGet,
        path: "/api/decks",
        body: BodyCap::Unread,
        handler: Handler::Blocking(catalog::get_decks),
    },
    Route {
        method: RouteMethod::Get,
        path: "/img/{*rest}",
        body: BodyCap::Unread,
        handler: Handler::Blocking(assets::get_img),
    },
    Route {
        method: RouteMethod::StateChangingGet,
        path: "/api/state",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::get_state),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/select",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(catalog::post_select),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/browse",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(catalog::post_browse),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/deck-drawer",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(catalog::post_deck_drawer),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/reset",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(catalog::post_reset),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/library/remove/preview",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(catalog::post_library_remove_preview),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/library/remove",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(catalog::post_library_remove),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/workspace/deadline",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(catalog::post_workspace_deadline),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/import",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(jobs::post_import),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/generate",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(jobs::post_generate),
    },
    Route {
        method: RouteMethod::StateChangingGet,
        path: "/api/generate",
        body: BodyCap::Unread,
        handler: Handler::Blocking(jobs::get_generate),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/generate/close",
        body: BodyCap::Unread,
        handler: Handler::Blocking(jobs::post_generate_close),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/share",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(jobs::post_share),
    },
    Route {
        method: RouteMethod::Get,
        path: "/api/share",
        body: BodyCap::Unread,
        handler: Handler::Blocking(jobs::get_share),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/share/close",
        body: BodyCap::Unread,
        handler: Handler::Blocking(jobs::post_share_close),
    },
    Route {
        method: RouteMethod::Get,
        path: "/api/share/zip",
        body: BodyCap::Unread,
        handler: Handler::Blocking(jobs::get_share_zip),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/receive",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(jobs::post_receive),
    },
    Route {
        method: RouteMethod::StateChangingGet,
        path: "/api/receive",
        body: BodyCap::Unread,
        handler: Handler::Blocking(jobs::get_receive),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/receive/close",
        body: BodyCap::Unread,
        handler: Handler::Blocking(jobs::post_receive_close),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/receive/zip",
        body: BodyCap::Capped(MAX_ZIP),
        handler: Handler::Blocking(jobs::post_receive_zip),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/deselect",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_deselect),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/grade",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_grade),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/skip",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_skip),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/introduce",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_introduce),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/check",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_check),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/choose",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_choose),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/hint",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_hint),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/confidence",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_confidence),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/remove",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_remove),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/restart",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_restart),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/ask",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_ask),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/ask/note",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_ask_note),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/ask/card/draft",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_ask_card_draft),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/ask/card/create",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_ask_card_create),
    },
    Route {
        method: RouteMethod::StateChangingGet,
        path: "/api/ask",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::get_ask),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/exam/start",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_exam_start),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/exam/generate",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(jobs::post_exam_generate),
    },
    Route {
        method: RouteMethod::Get,
        path: "/api/exam/preparing",
        body: BodyCap::Unread,
        handler: Handler::Blocking(jobs::get_exam_preparing),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/exam/generate/cancel",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(jobs::post_exam_generate_cancel),
    },
    Route {
        method: RouteMethod::StateChangingGet,
        path: "/api/exam",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::get_exam),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/exam/answer",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_exam_answer),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/exam/grade",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_exam_grade),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/exam/remediate",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_exam_remediate),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/exam/close",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_exam_close),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/augment/open",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_augment_open),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/augment/generate",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_augment_generate),
    },
    Route {
        method: RouteMethod::StateChangingGet,
        path: "/api/augment",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::get_augment),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/augment/remove",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_augment_remove),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/augment/close",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_augment_close),
    },
    Route {
        method: RouteMethod::Get,
        path: "/api/trace",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::get_trace),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/trace/predict",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_trace_predict),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/trace/grade",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_trace_grade),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/trace/restart",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_trace_restart),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/trace/ask",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_trace_ask),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/trace/ask/note",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_trace_ask_note),
    },
    Route {
        method: RouteMethod::StateChangingGet,
        path: "/api/trace/ask",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::get_trace_ask),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/trace/leave",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_trace_leave),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/walk",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_walk),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/tutorial",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_tutorial),
    },
    Route {
        method: RouteMethod::Get,
        path: "/api/walk",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::get_walk),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/walk/choose",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_walk_choose),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/walk/reveal",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_walk_reveal),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/walk/grade",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_walk_grade),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/walk/hint",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_walk_hint),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/walk/restart",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_walk_restart),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/walk/leave",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_walk_leave),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/walk/ask",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_walk_ask),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/walk/ask/note",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_walk_ask_note),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/walk/ask/card/draft",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::post_walk_ask_card_draft),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/walk/ask/card/create",
        body: BodyCap::Capped(MAX_JSON_BODY),
        handler: Handler::Blocking(study::post_walk_ask_card_create),
    },
    Route {
        method: RouteMethod::StateChangingGet,
        path: "/api/walk/ask",
        body: BodyCap::Unread,
        handler: Handler::Blocking(study::get_walk_ask),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/remote/ask",
        body: BodyCap::Capped(MAX_REMOTE_BODY),
        handler: Handler::Blocking(remote::post_remote_ask),
    },
    Route {
        method: RouteMethod::StateChangingGet,
        path: "/api/remote/ask",
        body: BodyCap::Unread,
        handler: Handler::Blocking(remote::get_remote_ask),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/remote/ask/draft",
        body: BodyCap::Capped(MAX_REMOTE_BODY),
        handler: Handler::Blocking(remote::post_remote_ask_draft),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/remote/ask/note",
        body: BodyCap::Capped(MAX_REMOTE_BODY),
        handler: Handler::Blocking(remote::post_remote_ask_note),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/remote/ask/card",
        body: BodyCap::Capped(MAX_REMOTE_BODY),
        handler: Handler::Blocking(remote::post_remote_ask_card),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/remote/exam/start",
        body: BodyCap::Capped(MAX_REMOTE_BODY),
        handler: Handler::Blocking(remote::post_remote_exam_start),
    },
    Route {
        method: RouteMethod::Get,
        path: "/api/remote/exam",
        body: BodyCap::Unread,
        handler: Handler::Blocking(remote::get_remote_exam),
    },
    Route {
        method: RouteMethod::Get,
        path: "/api/remote/exam/carried",
        body: BodyCap::Unread,
        handler: Handler::Blocking(remote::get_remote_exam_carried),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/remote/exam/close",
        body: BodyCap::Capped(MAX_REMOTE_BODY),
        handler: Handler::Blocking(remote::post_remote_exam_close),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/remote/exam/grading",
        body: BodyCap::Capped(MAX_GRADING_BODY),
        handler: Handler::Blocking(remote::post_remote_exam_grading),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/remote/exam/grading/remediate",
        body: BodyCap::Capped(MAX_GRADING_BODY),
        handler: Handler::Blocking(remote::post_remote_exam_grading),
    },
    Route {
        method: RouteMethod::Get,
        path: "/api/remote/exam/grading",
        body: BodyCap::Unread,
        handler: Handler::Blocking(remote::get_remote_exam_grading),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/remote/exam/grading/close",
        body: BodyCap::Capped(MAX_REMOTE_BODY),
        handler: Handler::Blocking(remote::post_remote_exam_grading_close),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/remote/generate",
        body: BodyCap::Capped(MAX_REMOTE_BODY),
        handler: Handler::Blocking(remote::post_remote_generate),
    },
    Route {
        method: RouteMethod::Get,
        path: "/api/remote/generate",
        body: BodyCap::Unread,
        handler: Handler::Blocking(remote::get_remote_generate),
    },
    Route {
        method: RouteMethod::Post,
        path: "/api/remote/generate/close",
        body: BodyCap::Unread,
        handler: Handler::Blocking(remote::post_remote_generate_close),
    },
];

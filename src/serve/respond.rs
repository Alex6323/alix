use std::path::Path;

use axum::{
    body::Body,
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
    response::Response,
};
use serde::{Deserialize, Serialize};

use crate::{
    scheduler::{Grade, keypoint_grade},
    trace::Delta,
};

pub(super) fn read_delta(request_body: &super::body::CappedBody) -> Option<Delta> {
    #[derive(Deserialize)]
    struct Body {
        delta: String,
    }
    let body: Body = super::json_body(request_body)?;
    Delta::from_key(body.delta.chars().next()?)
}

// Only /api/* is guarded: the HTML shell/assets/images stay open so the
// browser can bootstrap its token from the URL.
pub(super) fn is_authorized(
    path: &str,
    auth_header: Option<&str>,
    query_token: Option<&str>,
    token: Option<&str>,
) -> bool {
    let Some(token) = token else { return true };
    if !path.starts_with("/api/") {
        return true;
    }
    let presented = auth_header
        .and_then(|h| h.strip_prefix("Bearer "))
        .or(query_token);
    presented.is_some_and(|p| ct_eq(p.as_bytes(), token.as_bytes()))
}

// Scheme-blind: a TLS proxy that forwards `Host` serves the page as https.
pub(super) fn is_same_origin(origin: Option<&str>, host: Option<&str>) -> bool {
    let Some(origin) = origin else { return true };
    let authority = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"));
    match (authority, host) {
        (Some(authority), Some(host)) => authority.eq_ignore_ascii_case(host),
        _ => false,
    }
}

// Constant-time so checking the pairing token doesn't leak it through
// timing. Length is not secret, so an early mismatch return is safe.
pub(super) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub(super) fn query_param(url: &str, key: &str) -> Option<String> {
    let (_, query) = url.split_once('?')?;
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then(|| decode_query_component(v))?
    })
}

fn decode_query_component(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = bytes.get(index + 1..index + 3)?;
            let digits = std::str::from_utf8(hex).ok()?;
            decoded.push(u8::from_str_radix(digits, 16).ok()?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

pub(super) fn content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

pub(super) fn read_grade(request_body: &super::body::CappedBody) -> Option<Grade> {
    #[derive(Deserialize)]
    struct Body {
        grade: Option<String>,
        covered: Option<usize>,
        total: Option<usize>,
    }
    let body: Body = super::json_body(request_body)?;
    if let Some(g) = body.grade.as_deref() {
        return match g {
            "failed" => Some(Grade::Fail),
            "partly" => Some(Grade::Partial),
            "passed" => Some(Grade::Pass),
            _ => None,
        };
    }
    match (body.covered, body.total) {
        (Some(covered), Some(total)) => Some(keypoint_grade(covered, total)),
        _ => None,
    }
}

#[derive(Clone)]
pub(super) struct RequestHead {
    pub(super) method: String,
    pub(super) path: String,
    pub(super) target: String,
    pub(super) headers: HeaderMap,
}

impl RequestHead {
    pub(super) fn from_request<B>(request: &axum::http::Request<B>) -> Self {
        let uri = request.uri();
        RequestHead {
            method: request.method().as_str().to_string(),
            path: uri.path().to_string(),
            target: uri.path_and_query().map_or_else(
                || uri.path().to_string(),
                |target| target.as_str().to_string(),
            ),
            headers: request.headers().clone(),
        }
    }

    pub(super) fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }
}

pub(super) enum ReplyBody {
    Text(String),
    Data(Vec<u8>),
    Static(&'static [u8]),
    Lease {
        file: std::fs::File,
        length: u64,
        lease: tempfile::TempDir,
    },
}

pub(super) struct Reply {
    pub(super) status: u16,
    pub(super) body: ReplyBody,
    pub(super) headers: Vec<(&'static str, String)>,
}

impl Reply {
    fn new(body: ReplyBody) -> Self {
        Reply {
            status: 200,
            body,
            headers: Vec::new(),
        }
    }

    fn status(mut self, code: u16) -> Self {
        self.status = code;
        self
    }

    fn header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    pub(super) fn into_response(self) -> Response {
        let Reply {
            status,
            body,
            headers,
        } = self;
        let mut response = match body {
            ReplyBody::Text(text) => {
                let mut response = Response::new(Body::from(text));
                response.headers_mut().insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/plain; charset=UTF-8"),
                );
                response
            }
            ReplyBody::Data(bytes) => Response::new(Body::from(bytes)),
            ReplyBody::Static(bytes) => Response::new(Body::from(bytes)),
            ReplyBody::Lease {
                file,
                length,
                lease,
            } => {
                let mut response = Response::new(Body::new(super::body::PullArchiveBody::new(
                    file, length, lease,
                )));
                response
                    .headers_mut()
                    .insert(header::CONTENT_LENGTH, HeaderValue::from(length));
                response
            }
        };
        *response.status_mut() =
            StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        for (name, value) in headers {
            if let (Ok(name), Ok(value)) = (
                HeaderName::from_bytes(name.as_bytes()),
                HeaderValue::from_str(&value),
            ) {
                response.headers_mut().insert(name, value);
            }
        }
        response
    }
}

// no-cache forces revalidation (alix ships no version in its URLs, so a
// stale cache could show an old app after an upgrade); no-store excludes JSON.
const NO_CACHE: &str = "no-cache";
const NO_STORE: &str = "no-store";

pub(super) fn respond_json<T: Serialize>(head: &RequestHead, value: &T) -> Reply {
    respond_json_status(head, 200, value)
}

pub(super) fn respond_json_status<T: Serialize>(head: &RequestHead, code: u16, value: &T) -> Reply {
    log_http_error(head, code);
    json_reply(code, value)
}

/// A sync failure's message is path-free by construction, so it is the one
/// failure message that goes to the log as well as to stderr and the body.
pub(super) fn respond_sync_failure(
    head: &RequestHead,
    failure: &crate::sync::SyncFailure,
) -> Reply {
    eprintln!(
        "{} {} failed with 500: {} ({})",
        head.method,
        head.path,
        failure.message,
        failure.class.wire()
    );
    log_http_record(
        head,
        500,
        format_args!(" sync={} message={}", failure.class.wire(), failure.message),
    );
    json_reply(
        500,
        &super::dto::SyncFailureDto {
            class: failure.class.wire(),
            message: failure.message.clone(),
            remedy: failure.remedy(),
        },
    )
}

fn json_reply<T: Serialize>(code: u16, value: &T) -> Reply {
    let body = serde_json::to_string(value).unwrap_or_else(|_| "{}".to_string());
    Reply::new(ReplyBody::Text(body))
        .status(code)
        .header("Content-Type", "application/json; charset=utf-8")
        .header("Cache-Control", NO_STORE)
}

pub(super) fn respond_html(html: &str) -> Reply {
    Reply::new(ReplyBody::Text(html.to_string()))
        .header("Content-Type", "text/html; charset=utf-8")
        .header("Cache-Control", NO_CACHE)
}

pub(super) fn respond_asset(body: &str, content_type: &str) -> Reply {
    Reply::new(ReplyBody::Text(body.to_string()))
        .header("Content-Type", content_type)
        .header("Cache-Control", NO_CACHE)
}

// Unlike respond_bytes: vendored fonts never change shape at a URL, so they
// get a far-future immutable cache (fetched once, ever).
pub(super) fn respond_font(bytes: &'static [u8]) -> Reply {
    Reply::new(ReplyBody::Static(bytes))
        .header("Content-Type", "font/woff2")
        .header("Cache-Control", "public, max-age=31536000, immutable")
}

pub(super) fn respond_status(head: &RequestHead, code: u16) -> Reply {
    log_http_error(head, code);
    Reply::new(ReplyBody::Text(String::new())).status(code)
}

pub(super) fn respond_error(head: &RequestHead, code: u16, error: &dyn std::fmt::Display) -> Reply {
    report_failure(head, code, error);
    log_http_error(head, code);
    Reply::new(ReplyBody::Text(format!("{error:#}"))).status(code)
}

pub(super) fn respond_failure(
    head: &RequestHead,
    code: u16,
    error: &dyn std::fmt::Display,
    body: &str,
) -> Reply {
    report_failure(head, code, error);
    log_http_error(head, code);
    Reply::new(ReplyBody::Text(body.to_string())).status(code)
}

/// Printed, never logged: the log carries no paths.
pub(super) fn report_failure(head: &RequestHead, code: u16, error: &dyn std::fmt::Display) {
    eprintln!(
        "{} {} failed with {code}: {error:#}",
        head.method, head.path
    );
}

fn log_http_error(head: &RequestHead, code: u16) {
    log_http_record(head, code, format_args!(""));
}

fn log_http_record(head: &RequestHead, code: u16, tail: std::fmt::Arguments<'_>) {
    if code < 400 {
        return;
    }
    let path = head.path.as_str();
    let area = if path.starts_with("/api/") {
        "api"
    } else if path.starts_with("/img/") {
        "image"
    } else if path.starts_with("/fonts/") {
        "font"
    } else {
        "page"
    };
    crate::log::error(
        crate::log::ErrorKind::Http,
        format_args!("method={} area={area} status={code}{tail}", head.method),
    );
}

pub(super) fn respond_bytes(bytes: Vec<u8>, content_type: &str) -> Reply {
    Reply::new(ReplyBody::Data(bytes)).header("Content-Type", content_type)
}

// ASCII only (a header value must be); the alphanumeric check looks
// only at the stem, so a name filtered down to just an extension also falls back.
pub(super) fn download_filename(name: &str) -> String {
    let safe: String = name
        .chars()
        .filter(|c| c.is_ascii() && !c.is_ascii_control() && *c != '"' && *c != '\\')
        .collect();
    let stem = match safe.rfind('.') {
        Some(idx) => &safe[..idx],
        None => safe.as_str(),
    };
    if !stem.chars().any(|c| c.is_ascii_alphanumeric()) {
        "decks.zip".to_string()
    } else {
        safe
    }
}

// place_deck's suffix-strip is case-sensitive (else FILE.MD saves as FILE.MD.md);
// slicing 3 bytes off `name` is safe since lowercasing preserves ASCII byte length.
pub(super) fn normalize_md_extension(name: &str, lower_name: &str) -> String {
    if lower_name.ends_with(".md") {
        format!("{}.md", &name[..name.len() - 3])
    } else {
        name.to_string()
    }
}

// Unlike respond_bytes: Content-Disposition: attachment is what makes a
// browser offer save-as, needed for the zip export.
pub(super) fn respond_download(bytes: Vec<u8>, content_type: &str, filename: &str) -> Reply {
    download_reply(ReplyBody::Data(bytes), content_type, filename)
}

// A download always states its length, which the phone's sync client
// requires up front.
pub(super) fn respond_download_file(
    file: std::fs::File,
    length: u64,
    lease: tempfile::TempDir,
    content_type: &str,
    filename: &str,
) -> Reply {
    download_reply(
        ReplyBody::Lease {
            file,
            length,
            lease,
        },
        content_type,
        filename,
    )
}

fn download_reply(body: ReplyBody, content_type: &str, filename: &str) -> Reply {
    let disposition = format!("attachment; filename=\"{}\"", download_filename(filename));
    Reply::new(body)
        .header("Content-Type", content_type)
        .header("Cache-Control", NO_STORE)
        .header("Content-Disposition", disposition)
}

pub(super) fn serve_image_path(head: &RequestHead, path: Option<&Path>) -> Reply {
    match path {
        Some(path) => match std::fs::read(path) {
            Ok(bytes) => respond_bytes(bytes, content_type(path)),
            Err(_) => respond_status(head, 404),
        },
        None => respond_status(head, 404),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(method: &str, target: &str) -> RequestHead {
        RequestHead {
            method: method.to_string(),
            path: target.split('?').next().unwrap_or("").to_string(),
            target: target.to_string(),
            headers: HeaderMap::new(),
        }
    }

    #[test]
    fn error_responses_log_method_area_and_status_without_the_query() {
        let request = head("POST", "/api/grade?token=private-token");

        let lines = crate::log::capture(|| {
            respond_status(&request, 409);
        });

        assert_eq!(
            vec!["target=error kind=http method=POST area=api status=409\n".to_string()],
            lines
        );
        assert!(lines.iter().all(|line| !line.contains("private-token")));
    }

    #[test]
    fn a_sync_failure_is_logged_with_its_class_and_path_free_message() {
        let request = head("GET", "/api/sync/entries?token=private-token");
        let failure = crate::sync::SyncFailure::damaged("cannot read .alix/sync.toml");

        let lines = crate::log::capture(|| {
            respond_sync_failure(&request, &failure);
        });

        assert_eq!(
            vec![
                "target=error kind=http method=GET area=api status=500 \
                 sync=damaged-sync-state message=cannot read .alix/sync.toml\n"
                    .to_string()
            ],
            lines
        );
        assert!(lines.iter().all(|line| !line.contains("private-token")));
    }

    #[test]
    fn error_response_diagnostics_do_not_record_request_path_data() {
        let request = head("GET", "/api/private-card-front?token=private-token");

        let lines = crate::log::capture(|| {
            respond_status(&request, 404);
        });

        assert!(lines.iter().all(|line| {
            !line.contains("private-card-front") && !line.contains("private-token")
        }));
    }
}

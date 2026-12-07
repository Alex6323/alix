use std::{io::Read, path::Path};

use serde::{Deserialize, Serialize};
use tiny_http::{Header, Request, Response};

use crate::{
    scheduler::{Grade, keypoint_grade},
    trace::Delta,
};

pub(super) fn read_delta(request: &mut Request) -> Option<Delta> {
    #[derive(Deserialize)]
    struct Body {
        delta: String,
    }
    let body: Body = super::json_body(request)?;
    Delta::from_key(body.delta.chars().next()?)
}

pub(super) fn request_path(request: &Request) -> String {
    request.url().split('?').next().unwrap_or("").to_string()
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

pub(super) fn header_value<'a>(request: &'a Request, name: &'static str) -> Option<&'a str> {
    request
        .headers()
        .iter()
        .find(|h| h.field.equiv(name))
        .map(|h| h.value.as_str())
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

pub(super) fn read_grade(request: &mut Request) -> Option<Grade> {
    #[derive(Deserialize)]
    struct Body {
        grade: Option<String>,
        covered: Option<usize>,
        total: Option<usize>,
    }
    let body: Body = super::json_body(request)?;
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

// `take(cap + 1)` lets an oversized body read one byte past the cap, so an
// unbounded/lying reader is still capped by bytes actually read.
pub(super) fn read_capped(reader: impl Read, cap: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    if reader.take(cap as u64 + 1).read_to_end(&mut bytes).is_err() || bytes.len() > cap {
        None
    } else {
        Some(bytes)
    }
}

// no-cache forces revalidation (alix ships no version in its URLs, so a
// stale cache could show an old app after an upgrade); no-store excludes JSON.
pub(super) fn cache_header(policy: &'static [u8]) -> Header {
    Header::from_bytes(&b"Cache-Control"[..], policy).unwrap()
}

pub(super) fn respond_json<T: Serialize>(request: Request, value: &T) {
    respond_json_status(request, 200, value);
}

pub(super) fn respond_json_status<T: Serialize>(request: Request, code: u16, value: &T) {
    log_http_error(&request, code);
    send_json(request, code, value);
}

/// A sync failure's message is path-free by construction, so it is the one
/// failure message that goes to the log as well as to stderr and the body.
pub(super) fn respond_sync_failure(request: Request, failure: &crate::sync::SyncFailure) {
    eprintln!(
        "{} {} failed with 500: {} ({})",
        request.method(),
        request_path(&request),
        failure.message,
        failure.class.wire()
    );
    log_http_record(
        &request,
        500,
        format_args!(" sync={} message={}", failure.class.wire(), failure.message),
    );
    send_json(
        request,
        500,
        &super::dto::SyncFailureDto {
            class: failure.class.wire(),
            message: failure.message.clone(),
            remedy: failure.remedy(),
        },
    );
}

fn send_json<T: Serialize>(request: Request, code: u16, value: &T) {
    let body = serde_json::to_string(value).unwrap_or_else(|_| "{}".to_string());
    let header = Header::from_bytes(
        &b"Content-Type"[..],
        &b"application/json; charset=utf-8"[..],
    )
    .unwrap();
    let _ = request.respond(
        Response::from_string(body)
            .with_status_code(code)
            .with_header(header)
            .with_header(cache_header(b"no-store")),
    );
}

pub(super) fn respond_html(request: Request, html: &str) {
    let header =
        Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]).unwrap();
    let _ = request.respond(
        Response::from_string(html.to_string())
            .with_header(header)
            .with_header(cache_header(b"no-cache")),
    );
}

pub(super) fn respond_asset(request: Request, body: &str, content_type: &str) {
    let header = Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes()).unwrap();
    let _ = request.respond(
        Response::from_string(body.to_string())
            .with_header(header)
            .with_header(cache_header(b"no-cache")),
    );
}

// Unlike respond_bytes: vendored fonts never change shape at a URL, so they
// get a far-future immutable cache (fetched once, ever).
pub(super) fn respond_font(request: Request, bytes: &'static [u8]) {
    let header = Header::from_bytes(&b"Content-Type"[..], &b"font/woff2"[..]).unwrap();
    let _ = request.respond(
        Response::from_data(bytes)
            .with_header(header)
            .with_header(cache_header(b"public, max-age=31536000, immutable")),
    );
}

pub(super) fn respond_status(request: Request, code: u16) {
    log_http_error(&request, code);
    let _ = request.respond(Response::from_string(String::new()).with_status_code(code));
}

pub(super) fn respond_error(request: Request, code: u16, error: &dyn std::fmt::Display) {
    report_failure(&request, code, error);
    log_http_error(&request, code);
    let _ = request.respond(Response::from_string(format!("{error:#}")).with_status_code(code));
}

pub(super) fn respond_failure(
    request: Request,
    code: u16,
    error: &dyn std::fmt::Display,
    body: &str,
) {
    report_failure(&request, code, error);
    log_http_error(&request, code);
    let _ = request.respond(Response::from_string(body).with_status_code(code));
}

/// Printed, never logged: the log carries no paths.
pub(super) fn report_failure(request: &Request, code: u16, error: &dyn std::fmt::Display) {
    eprintln!(
        "{} {} failed with {code}: {error:#}",
        request.method(),
        request_path(request)
    );
}

fn log_http_error(request: &Request, code: u16) {
    log_http_record(request, code, format_args!(""));
}

fn log_http_record(request: &Request, code: u16, tail: std::fmt::Arguments<'_>) {
    if code < 400 {
        return;
    }
    let path = request_path(request);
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
        format_args!(
            "method={} area={area} status={code}{tail}",
            request.method()
        ),
    );
}

pub(super) fn respond_bytes(request: Request, bytes: Vec<u8>, content_type: &str) {
    let header = Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes()).unwrap();
    let _ = request.respond(Response::from_data(bytes).with_header(header));
}

// ASCII only (tiny_http header values must be); the alphanumeric check looks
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
pub(super) fn respond_download(
    request: Request,
    bytes: Vec<u8>,
    content_type: &str,
    filename: &str,
) {
    let content_type_header =
        Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes()).unwrap();
    let disposition = format!("attachment; filename=\"{}\"", download_filename(filename));
    let response = Response::from_data(bytes)
        .with_chunked_threshold(usize::MAX)
        .with_header(content_type_header)
        .with_header(cache_header(b"no-store"));
    let _ = match Header::from_bytes(&b"Content-Disposition"[..], disposition.as_bytes()) {
        Ok(disposition_header) => request.respond(response.with_header(disposition_header)),
        Err(_) => request.respond(response),
    };
}

pub(super) fn respond_download_file(
    request: Request,
    file: std::fs::File,
    content_type: &str,
    filename: &str,
) {
    let content_type_header =
        Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes()).unwrap();
    let disposition = format!("attachment; filename=\"{}\"", download_filename(filename));
    // tiny_http chunks any body above 32 KiB by default; a download always
    // states its length, which the phone's sync client requires up front.
    let response = Response::from_file(file)
        .with_chunked_threshold(usize::MAX)
        .with_header(content_type_header)
        .with_header(cache_header(b"no-store"));
    let _ = match Header::from_bytes(&b"Content-Disposition"[..], disposition.as_bytes()) {
        Ok(disposition_header) => request.respond(response.with_header(disposition_header)),
        Err(_) => request.respond(response),
    };
}

pub(super) fn serve_image_path(request: Request, path: Option<&Path>) {
    match path {
        Some(path) => match std::fs::read(path) {
            Ok(bytes) => respond_bytes(request, bytes, content_type(path)),
            Err(_) => respond_status(request, 404),
        },
        None => respond_status(request, 404),
    }
}

#[cfg(test)]
mod tests {
    use tiny_http::{Method, TestRequest};

    use super::*;

    #[test]
    fn error_responses_log_method_area_and_status_without_the_query() {
        let request: Request = TestRequest::new()
            .with_method(Method::Post)
            .with_path("/api/grade?token=private-token")
            .into();

        let lines = crate::log::capture(|| respond_status(request, 409));

        assert_eq!(
            vec!["target=error kind=http method=POST area=api status=409\n".to_string()],
            lines
        );
        assert!(lines.iter().all(|line| !line.contains("private-token")));
    }

    #[test]
    fn a_sync_failure_is_logged_with_its_class_and_path_free_message() {
        let request: Request = TestRequest::new()
            .with_method(Method::Get)
            .with_path("/api/sync/entries?token=private-token")
            .into();
        let failure = crate::sync::SyncFailure::damaged("cannot read .alix/sync.toml");

        let lines = crate::log::capture(|| respond_sync_failure(request, &failure));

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
        let request: Request = TestRequest::new()
            .with_method(Method::Get)
            .with_path("/api/private-card-front?token=private-token")
            .into();

        let lines = crate::log::capture(|| respond_status(request, 404));

        assert!(lines.iter().all(|line| {
            !line.contains("private-card-front") && !line.contains("private-token")
        }));
    }
}

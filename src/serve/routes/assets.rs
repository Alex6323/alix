use super::super::*;

pub(in crate::serve) fn get_page(state: &AppState, _head: &RequestHead) -> Reply {
    let audience = state.shared.audience;
    respond_html(app_page(audience))
}

pub(in crate::serve) fn get_theme_css(_state: &AppState, _head: &RequestHead) -> Reply {
    respond_asset(THEME_CSS, "text/css; charset=utf-8")
}

pub(in crate::serve) fn get_theme_js(_state: &AppState, _head: &RequestHead) -> Reply {
    respond_asset(THEME_JS, "application/javascript; charset=utf-8")
}

pub(in crate::serve) fn get_fonts(_state: &AppState, head: &RequestHead) -> Reply {
    match font_bytes(&head.path["/fonts/".len()..]) {
        Some(bytes) => respond_font(bytes),
        None => respond_status(head, 404),
    }
}

pub(in crate::serve) fn get_alix_logo_js(_state: &AppState, _head: &RequestHead) -> Reply {
    respond_asset(ALIX_LOGO_JS, "application/javascript; charset=utf-8")
}

pub(in crate::serve) fn get_img(
    state: &AppState,
    head: &RequestHead,
    _request_body: CappedBody,
) -> Reply {
    let study = &state.study;
    let catalog = &state.catalog;
    let name = &head.path["/img/".len()..];
    match study.image_path(name.to_string()) {
        Some(ImageSource::Active(Some(path))) => serve_image_path(head, Some(&path)),
        Some(ImageSource::Active(None) | ImageSource::NoActive) => {
            match catalog.launcher_icon(name.to_string()) {
                Some(path) => serve_image_path(head, path.as_deref()),
                None => respond_status(head, 503),
            }
        }
        None => respond_status(head, 503),
    }
}

pub(in crate::serve) fn get_web_asset(_state: &AppState, head: &RequestHead) -> Reply {
    match web_asset(&head.path) {
        Some((body, content_type)) => respond_asset(body, content_type),
        None => respond_status(head, 404),
    }
}

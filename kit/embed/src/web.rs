// SPDX-License-Identifier: MIT
//! Requests for a built web app, answered from its embedded folder.

use std::borrow::Cow;

use axum::{
    body::Body,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};

use crate::{File, Folder, media_type};

const PAGE: &str = "index.html";
/// Where the files are whose names carry a hash of their content (Vite's `build.assetsDir`).
const ASSETS: &str = "assets/";
const NOT_BUILT: &str = "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>No web app</title>\
<body><h1>No web app</h1><p>This program was built without its web app: build the web app, then the program again.</p>";

/// Answers requests for a web app with one page (`index.html`) that finds its way from the address: a file of the folder,
/// or the page. Cheap to make, for each request.
///
/// ```
/// use kernoid_embed::{File, Folder, Web};
///
/// // From the build script: kernoid_embed::folder!("web")
/// static WEB: Folder = Folder::new(&[File::new("index.html", b"<base href=\"BASE\">", "\"1\"")]);
/// let web = Web::new(&WEB, "default-src 'self'").page(|html| html.replace("BASE", "/notes/"));
/// let answer = web.answer("/some/note", &axum::http::HeaderMap::new());
/// assert_eq!(answer.status(), 200);
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Web<'a, F = fn(&str) -> String> {
    folder: &'a Folder,
    policy: &'a str,
    not_built: &'static str,
    page: Option<F>,
}

impl<'a> Web<'a> {
    /// The web app in `folder`, every answer with the Content-Security-Policy `policy`.
    pub const fn new(folder: &'a Folder, policy: &'a str) -> Self {
        Self { folder, policy, not_built: NOT_BUILT, page: None }
    }
}

impl<'a, F: Fn(&str) -> String> Web<'a, F> {
    /// The HTML shown when the web app was not built, in place of a general one. The policy holds for it, too: one
    /// without `'unsafe-inline'` ignores its inline styles.
    #[must_use]
    pub const fn not_built(mut self, html: &'static str) -> Self {
        self.not_built = html;
        self
    }

    /// Changes `index.html` before it is sent. Such a page has no `ETag`: it is sent anew every time.
    #[must_use]
    pub fn page<G: Fn(&str) -> String>(self, change: G) -> Web<'a, G> {
        Web { folder: self.folder, policy: self.policy, not_built: self.not_built, page: Some(change) }
    }

    /// The answer to a `GET` of `path` – the request's, or what is left of it below the app's own – with the request's
    /// `headers`.
    ///
    /// # Panics
    ///
    /// When the policy holds characters no header may have.
    pub fn answer(&self, path: &str, headers: &HeaderMap) -> Response {
        let mut response = self.found(path.trim_start_matches('/'), headers);
        let set = response.headers_mut();
        set.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_str(self.policy).expect("a policy of visible characters"),
        );
        set.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        set.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
        set.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-cache"));
        response
    }

    fn found(&self, path: &str, headers: &HeaderMap) -> Response {
        let Some(page) = self.folder.get(PAGE) else {
            return ([(header::CONTENT_TYPE, media_type(PAGE))], self.not_built).into_response();
        };
        let name = if path.is_empty() || path.ends_with('/') {
            Cow::Owned(format!("{path}{PAGE}"))
        } else {
            Cow::Borrowed(path)
        };
        let file = match self.folder.get(&name) {
            Some(file) => file,
            None if path.starts_with(ASSETS) => return StatusCode::NOT_FOUND.into_response(),
            None => page,
        };
        if file.path() == PAGE
            && let Some(change) = &self.page
        {
            let html = change(&String::from_utf8_lossy(file.data()));
            return ([(header::CONTENT_TYPE, file.media_type())], html).into_response();
        }
        let mut response = if is_current(file, headers) {
            StatusCode::NOT_MODIFIED.into_response()
        } else {
            ([(header::CONTENT_TYPE, file.media_type())], Body::from(file.data())).into_response()
        };
        let set = response.headers_mut();
        set.insert(header::ETAG, HeaderValue::from_static(file.etag()));
        if file.path().starts_with(ASSETS) {
            set.insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=31536000, immutable"));
        }
        response
    }
}

/// Whether the browser has the file as it is: `If-None-Match`, compared weakly (RFC 9110, 13.1.2) – a proxy that
/// compresses makes the tag a weak one.
fn is_current(file: &File, headers: &HeaderMap) -> bool {
    headers.get_all(header::IF_NONE_MATCH).iter().filter_map(|value| value.to_str().ok()).any(|value| {
        value.trim() == "*" || value.split(',').any(|tag| tag.trim().trim_start_matches("W/") == file.etag())
    })
}

#[cfg(test)]
mod tests {
    use http_body_util::BodyExt;

    use super::*;

    static BUILT: Folder = Folder::new(&[
        File::new("assets/app-1234.js", b"run()", "\"js\""),
        File::new("help/index.html", b"help", "\"help\""),
        File::new("index.html", b"<title>app</title>", "\"page\""),
        File::new("logo.svg", b"<svg/>", "\"logo\""),
    ]);
    static EMPTY: Folder = Folder::new(&[]);
    const POLICY: &str = "default-src 'self'";

    async fn body(response: Response) -> String {
        String::from_utf8(response.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap()
    }

    fn having(tag: &str) -> HeaderMap {
        HeaderMap::from_iter([(header::IF_NONE_MATCH, HeaderValue::from_str(tag).unwrap())])
    }

    #[tokio::test]
    async fn a_file_or_the_page() {
        let web = Web::new(&BUILT, POLICY);
        for (path, media_type, content) in [
            ("/", "text/html; charset=utf-8", "<title>app</title>"),
            ("", "text/html; charset=utf-8", "<title>app</title>"),
            ("/index.html", "text/html; charset=utf-8", "<title>app</title>"),
            ("/notes/7", "text/html; charset=utf-8", "<title>app</title>"),
            ("/blob/main/README.md", "text/html; charset=utf-8", "<title>app</title>"),
            ("/notes/", "text/html; charset=utf-8", "<title>app</title>"),
            ("/help/", "text/html; charset=utf-8", "help"),
            ("/logo.svg", "image/svg+xml", "<svg/>"),
        ] {
            let answer = web.answer(path, &HeaderMap::new());
            assert_eq!(answer.status(), StatusCode::OK, "{path}");
            assert_eq!(answer.headers()[header::CONTENT_TYPE], media_type, "{path}");
            assert_eq!(answer.headers()[header::CACHE_CONTROL], "no-cache", "{path}");
            assert_eq!(answer.headers()[header::CONTENT_SECURITY_POLICY], POLICY);
            assert_eq!(answer.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
            assert_eq!(answer.headers()[header::REFERRER_POLICY], "no-referrer");
            assert_eq!(body(answer).await, content, "{path}");
        }
    }

    /// During an update a browser may ask for the asset of another version: it must not keep a page in its place.
    #[tokio::test]
    async fn assets_are_kept_and_missing_ones_not_found() {
        let web = Web::new(&BUILT, POLICY);
        let asset = web.answer("/assets/app-1234.js", &HeaderMap::new());
        assert_eq!(asset.headers()[header::CONTENT_TYPE], "text/javascript; charset=utf-8");
        assert_eq!(asset.headers()[header::CACHE_CONTROL], "public, max-age=31536000, immutable");
        assert_eq!(body(asset).await, "run()");
        for path in ["/assets/app-9999.js", "/assets/", "/assets/deeper/x.css"] {
            let missing = web.answer(path, &HeaderMap::new());
            assert_eq!(missing.status(), StatusCode::NOT_FOUND, "{path}");
            assert_eq!(missing.headers()[header::CACHE_CONTROL], "no-cache", "{path}");
            assert_eq!(missing.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        }
    }

    #[tokio::test]
    async fn what_the_browser_has_is_not_sent_again() {
        let web = Web::new(&BUILT, POLICY);
        for tag in ["\"page\"", "W/\"page\"", "\"old\", \"page\"", "*"] {
            let answer = web.answer("/notes/7", &having(tag));
            assert_eq!(answer.status(), StatusCode::NOT_MODIFIED, "{tag}");
            assert_eq!(answer.headers()[header::ETAG], "\"page\"");
            assert_eq!(answer.headers()[header::CONTENT_SECURITY_POLICY], POLICY);
            assert_eq!(body(answer).await, "");
        }
        for tag in ["\"old\"", "page", "\"logo\""] {
            assert_eq!(web.answer("/", &having(tag)).status(), StatusCode::OK, "{tag}");
        }
        let asset = web.answer("/assets/app-1234.js", &having("\"js\""));
        assert_eq!(asset.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(asset.headers()[header::CACHE_CONTROL], "public, max-age=31536000, immutable");
    }

    #[tokio::test]
    async fn a_changed_page_is_sent_every_time() {
        let web = Web::new(&BUILT, POLICY).page(|html| html.replace("app", "nonce"));
        let answer = web.answer("/notes/7", &having("\"page\""));
        assert_eq!(answer.status(), StatusCode::OK);
        assert!(!answer.headers().contains_key(header::ETAG));
        assert_eq!(body(answer).await, "<title>nonce</title>");
        assert_eq!(body(web.answer("/help/", &HeaderMap::new())).await, "help", "only the app's page");
        assert_eq!(body(web.answer("/assets/app-1234.js", &HeaderMap::new())).await, "run()");
    }

    #[tokio::test]
    async fn without_a_build_it_says_so() {
        let answer = Web::new(&EMPTY, POLICY).answer("/", &HeaderMap::new());
        assert_eq!(answer.headers()[header::CONTENT_TYPE], "text/html; charset=utf-8");
        assert_eq!(answer.headers()[header::CONTENT_SECURITY_POLICY], POLICY);
        assert!(body(answer).await.contains("built without its web app"));
        let own = Web::new(&EMPTY, POLICY).not_built("<p>the API alone").answer("/x", &HeaderMap::new());
        assert_eq!(body(own).await, "<p>the API alone");
    }
}

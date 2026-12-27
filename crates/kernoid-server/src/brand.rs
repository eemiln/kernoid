// SPDX-License-Identifier: AGPL-3.0-or-later
//! The brand of a program that has kernoid built in ([`crate::embedded`]): its name, its logo and its accent colour in
//! place of kernoid's, wherever people without administration rights look – the login UI, the account and the rest of the
//! web app, links to files, and mail. Without one, everything is kernoid's, to the byte.
//!
//! The pages are built once, for every program; on their way out ([`dress`]) they get the program's title, icon and
//! manifest, a `<meta name="kernoid-brand">` that the scripts read, and a style sheet. All of it comes from this origin,
//! below `/login/brand/`, so the pages keep their strict Content-Security-Policy: nothing inline, nothing from
//! elsewhere. A logo is only ever shown as an image, where a browser runs no script of an SVG; opened by its own address,
//! its answer has a policy that allows nothing and puts it into a sandbox.

use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::Request,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::get,
};
use bytes::Bytes;
use kernoid_platform::notify::Letterhead;

/// The longest name, in characters.
const MAX_NAME: usize = 64;
/// The largest picture: every mail carries the logo, if it is a PNG.
const MAX_PICTURE: usize = 256 * 1024;
/// The largest page or manifest that is rewritten; those of kernoid are a few KiB.
const MAX_PAGE: usize = 1024 * 1024;
/// WCAG 2.2, 1.4.3: text against its ground.
const CONTRAST: f64 = 4.5;
/// The grounds the accent has to be read on: the light theme's page, and the lightest of the dark theme's surfaces.
const LIGHT_GROUND: Color = Color([0xf3, 0xf6, 0xf7]);
const DARK_GROUND: Color = Color([0x1a, 0x20, 0x27]);

/// What a picture opened by its own address may do: nothing. Its own styles count, as they do in an image.
const PICTURE_POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; sandbox";

/// What is wrong with a brand.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum BrandError {
    #[error("a brand's name has 1 to {MAX_NAME} characters and no control characters")]
    Name,
    #[error("{0} is not an SVG or a PNG")]
    Picture(&'static str),
    #[error("{0} is larger than {max} KiB", max = MAX_PICTURE / 1024)]
    TooLarge(&'static str),
    #[error("{0:?} is not a colour: write #rrggbb")]
    Color(String),
    #[error(
        "{color} is hard to read on the {theme} ground: a contrast of {contrast:.2}:1, at least {CONTRAST}:1 is needed"
    )]
    Contrast { color: String, theme: &'static str, contrast: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Color([u8; 3]);

impl Color {
    fn parse(text: &str) -> Result<Self, BrandError> {
        let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6);
        let digits = digits.filter(|digits| digits.bytes().all(|digit| digit.is_ascii_hexdigit()));
        let value = digits.and_then(|digits| u32::from_str_radix(digits, 16).ok());
        let [_, red, green, blue] = value.ok_or_else(|| BrandError::Color(text.to_owned()))?.to_be_bytes();
        Ok(Self([red, green, blue]))
    }

    /// The relative luminance of WCAG 2.2.
    fn luminance(self) -> f64 {
        let [red, green, blue] = self.0.map(|channel| {
            let value = f64::from(channel) / 255.0;
            if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        });
        0.2126 * red + 0.7152 * green + 0.0722 * blue
    }

    fn contrast(self, other: Self) -> f64 {
        let (one, two) = (self.luminance(), other.luminance());
        (one.max(two) + 0.05) / (one.min(two) + 0.05)
    }

    fn readable_on(self, ground: Self, theme: &'static str) -> Result<Self, BrandError> {
        let contrast = self.contrast(ground);
        if contrast < CONTRAST {
            return Err(BrandError::Contrast { color: self.to_string(), theme, contrast });
        }
        Ok(self)
    }

    fn soft(self, share: &str) -> String {
        let [red, green, blue] = self.0;
        format!("rgb({red} {green} {blue} / {share})")
    }
}

impl std::fmt::Display for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [red, green, blue] = self.0;
        write!(f, "#{red:02x}{green:02x}{blue:02x}")
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Picture {
    data: Bytes,
    /// Width and height of a PNG; an SVG has any.
    size: Option<(u32, u32)>,
}

impl Picture {
    fn read(data: Bytes, what: &'static str) -> Result<Self, BrandError> {
        if data.len() > MAX_PICTURE {
            return Err(BrandError::TooLarge(what));
        }
        if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            // The first chunk is IHDR: length, type, width, height.
            let number = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
            let size = number(16).zip(number(20)).filter(|(width, height)| *width > 0 && *height > 0);
            return match size {
                Some(size) if data.get(12..16) == Some(b"IHDR") => Ok(Self { data, size: Some(size) }),
                _ => Err(BrandError::Picture(what)),
            };
        }
        let svg = std::str::from_utf8(&data).is_ok_and(|text| {
            text.trim_start_matches('\u{feff}').trim_start().starts_with('<') && text.contains("<svg")
        });
        if svg { Ok(Self { data, size: None }) } else { Err(BrandError::Picture(what)) }
    }

    fn media_type(&self) -> &'static str {
        if self.size.is_some() { "image/png" } else { "image/svg+xml" }
    }

    fn png(&self) -> Option<&Bytes> {
        self.size.map(|_| &self.data)
    }
}

/// A program's name, logo, icon and accent colour, checked when they are given.
///
/// ```
/// use kernoid_server::embedded::Brand;
///
/// let on_light = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 3"><path d="M0 0h9v3H0z"/></svg>"#;
/// let on_dark = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 3"><path fill="#fff" d="M0 0h9v3H0z"/></svg>"##;
/// let brand = Brand::new("Music School")?
///     .logo(on_light, on_dark)? // or include_bytes!("logo.svg").as_slice(), …
///     .accent("#8a1c4a", "#f29bbf")?; // for light and for dark
/// # let _ = brand; Ok::<(), kernoid_server::embedded::BrandError>(())
/// ```
#[derive(Clone, PartialEq, Eq)]
pub struct Brand {
    name: String,
    logo: Option<(Picture, Picture)>,
    icon: Option<Picture>,
    accent: Option<(Color, Color)>,
}

impl std::fmt::Debug for Brand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Brand")
            .field("name", &self.name)
            .field("logo", &self.logo.is_some())
            .field("icon", &self.icon.is_some())
            .field("accent", &self.accent)
            .finish()
    }
}

impl Brand {
    /// The program's name as people know it. Alone, it stands where the logo would.
    pub fn new(name: &str) -> Result<Self, BrandError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
            return Err(BrandError::Name);
        }
        Ok(Self { name: name.to_owned(), logo: None, icon: None, accent: None })
    }

    /// The logo as it is on a light and on a dark ground, each an SVG or a PNG of at most 256 KiB. Mail shows it if the
    /// one for a light ground is a PNG, since mail programs show no SVG, and else the name.
    pub fn logo(mut self, on_light: impl Into<Bytes>, on_dark: impl Into<Bytes>) -> Result<Self, BrandError> {
        let on_light = Picture::read(on_light.into(), "the logo for a light ground")?;
        self.logo = Some((on_light, Picture::read(on_dark.into(), "the logo for a dark ground")?));
        Ok(self)
    }

    /// A square icon for the browser's tab, a phone's home screen and notifications: an SVG or, for all three, a PNG.
    /// Without it, the tab has the logo, the others none.
    pub fn icon(mut self, icon: impl Into<Bytes>) -> Result<Self, BrandError> {
        self.icon = Some(Picture::read(icon.into(), "the icon")?);
        Ok(self)
    }

    /// The colour of buttons, links and what is chosen, as `#rrggbb`, on a light and on a dark ground. Hardly any colour
    /// can be read on both, so there are two; one with a contrast of less than 4.5:1 (WCAG 2.2, 1.4.3) is refused.
    pub fn accent(mut self, on_light: &str, on_dark: &str) -> Result<Self, BrandError> {
        let on_light = Color::parse(on_light)?.readable_on(LIGHT_GROUND, "light")?;
        self.accent = Some((on_light, Color::parse(on_dark)?.readable_on(DARK_GROUND, "dark")?));
        Ok(self)
    }

    /// Its name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The head of its mail.
    pub(crate) fn letterhead(&self) -> Letterhead {
        Letterhead {
            name: self.name.clone(),
            logo: self.logo.as_ref().and_then(|(on_light, _)| on_light.png()).map(|png| png.to_vec()),
            accent: self.accent.map(|(on_light, _)| on_light.to_string()),
        }
    }

    /// The style sheet, which comes after the page's own: the accent in place of the page's (`web/login/src/style.css`,
    /// `web/app/src/style.css`), and which of the two logos is shown – by the theme, as the page decides it.
    fn style(&self) -> String {
        // White, or the dark theme's ground, on the accent: the accent is read on grounds next to these.
        let colors = |own: Color, other: Color, on: &str, share: &str| {
            let soft = own.soft(share);
            format!(
                "--accent: {own}; --accent-text: {on}; --accent-soft: {soft}; --mint: {own}; --mint-inverse: {other};"
            )
        };
        let (light, dark) = match self.accent {
            Some((light, dark)) => (colors(light, dark, "#ffffff", "0.1"), colors(dark, light, "#0b0d10", "0.12")),
            None => Default::default(),
        };
        let light = |root: &str| {
            format!(
                "{root} {{ {light} }}\n{root} .brand-on-light {{ display: block; }}\n{root} .brand-on-dark {{ display: none; }}\n"
            )
        };
        format!(
            ":root {{ {dark} }}\n.brand-logo {{ height: 40px; width: auto; max-width: 100%; object-fit: contain; \
             object-position: left; }}\n.brand-on-light {{ display: none; }}\n\
             .brand-on-dark {{ display: block; }}\n\
             @media (prefers-color-scheme: light) {{\n{}}}\n{}",
            light(":root:not([data-theme=\"dark\"])"),
            light(":root[data-theme=\"light\"]"),
        )
    }

    /// The `<link>`s of the icon.
    fn icon_links(&self) -> String {
        let link = |picture: &Picture, path: &str, more: &str| {
            format!("<link rel=\"icon\" href=\"/login/brand/{path}\" type=\"{}\"{more}>", picture.media_type())
        };
        match (&self.icon, &self.logo) {
            (Some(icon), _) => {
                let touch = "<link rel=\"apple-touch-icon\" href=\"/login/brand/icon\">";
                link(icon, "icon", "") + if icon.png().is_some() { touch } else { "" }
            }
            (None, Some((on_light, on_dark))) => {
                link(on_light, "logo-on-light", " media=\"(prefers-color-scheme: light)\"")
                    + &link(on_dark, "logo-on-dark", " media=\"(prefers-color-scheme: dark)\"")
            }
            // None, said so: a browser would ask for /favicon.ico.
            (None, None) => "<link rel=\"icon\" href=\"data:,\">".to_owned(),
        }
    }

    /// A page of the login UI or the web app in this brand.
    fn page(&self, page: &str) -> String {
        let name = escape(&self.name);
        let mut out = String::with_capacity(page.len() + 512);
        let mut rest = page;
        while let Some(start) = rest.find("<link ") {
            let Some(length) = rest[start..].find('>') else { break };
            let (before, tag) = (&rest[..start], &rest[start..=start + length]);
            out.push_str(before);
            if !tag.contains("rel=\"icon\"") && !tag.contains("rel=\"apple-touch-icon\"") {
                out.push_str(tag);
            }
            rest = &rest[start + length + 1..];
        }
        out.push_str(rest);
        if let (Some(start), Some(end)) = (out.find("<title>"), out.find("</title>"))
            && start < end
        {
            let title = out[start..end].replace("kernoid", &name);
            out.replace_range(start..end, &title);
        }
        let logo = if self.logo.is_some() { " data-logo" } else { "" };
        let head = format!(
            "<meta name=\"kernoid-brand\" content=\"{name}\"{logo}>{}<link rel=\"stylesheet\" href=\"/login/brand/style.css\">",
            self.icon_links()
        );
        match out.find("</head>") {
            Some(at) => out.insert_str(at, &head),
            None => out.insert_str(0, &head),
        }
        out
    }

    /// A web app's manifest in this brand.
    fn manifest(&self, manifest: &[u8]) -> Option<Vec<u8>> {
        let mut manifest: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(manifest).ok()?;
        manifest.insert("name".into(), self.name.as_str().into());
        manifest.insert("short_name".into(), self.name.as_str().into());
        let icons = self.icon.iter().map(|icon| {
            let sizes = icon.size.map_or("any".to_owned(), |(width, height)| format!("{width}x{height}"));
            serde_json::json!({ "src": "/login/brand/icon", "sizes": sizes, "type": icon.media_type() })
        });
        manifest.insert("icons".into(), icons.collect());
        serde_json::to_vec(&manifest).ok()
    }
}

pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// An answer with the pictures and the style sheet, asked for again only when another build has others.
fn resource(data: Bytes, media_type: &'static str, policy: &'static str, headers: &HeaderMap) -> Response {
    let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &data);
    let tag = format!("\"{}\"", kernoid_codec::base64::URL_SAFE_NO_PAD.encode(&hash.as_ref()[..18]));
    let known = headers.get(header::IF_NONE_MATCH).and_then(|value| value.to_str().ok());
    let known = known.is_some_and(|known| known.split(',').any(|known| known.trim().trim_start_matches("W/") == tag));
    let mut response = if known { StatusCode::NOT_MODIFIED.into_response() } else { data.into_response() };
    let answer = response.headers_mut();
    if !known {
        answer.insert(header::CONTENT_TYPE, HeaderValue::from_static(media_type));
    }
    if let Ok(tag) = HeaderValue::from_str(&tag) {
        answer.insert(header::ETAG, tag);
    }
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, policy),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-cache"),
    ] {
        answer.insert(name, HeaderValue::from_static(value));
    }
    response
}

fn picture(picture: &Picture, headers: &HeaderMap) -> Response {
    resource(picture.data.clone(), picture.media_type(), PICTURE_POLICY, headers)
}

/// The routes below `/login/brand`.
pub(crate) fn routes(brand: &Arc<Brand>) -> Router {
    let mut router = Router::new();
    let style = Bytes::from(brand.style());
    router = router.route(
        "/style.css",
        get(async move |headers: HeaderMap| resource(style.clone(), "text/css", "default-src 'none'", &headers)),
    );
    let logos = brand.logo.clone().map(|(light, dark)| [("/logo-on-light", light), ("/logo-on-dark", dark)]);
    let icon = brand.icon.clone().map(|icon| ("/icon", icon));
    for (path, shown) in logos.into_iter().flatten().chain(icon) {
        router = router.route(path, get(async move |headers: HeaderMap| picture(&shown, &headers)));
    }
    router
}

/// The icons of kernoid that a page, a phone or the worker of notifications (`web/app/public/push-worker.js`) asks for
/// by name.
const ICONS: [&str; 3] = ["/icon-192.png", "/icon-512.png", "/apple-touch-icon.png"];

/// The login UI and the web app in the brand: pages and manifests rewritten, kernoid's icons replaced; everything else
/// passes.
pub(crate) async fn dress(brand: Arc<Brand>, mut request: Request, next: Next) -> Response {
    let path = request.uri().path();
    if ICONS.contains(&path) {
        let icon = brand.icon.as_ref().filter(|icon| icon.png().is_some());
        return match icon {
            Some(icon) => picture(icon, request.headers()),
            None => crate::problem::not_found().await.into_response(),
        };
    }
    let manifest = path.ends_with(".webmanifest");
    // An address without an extension is a page of the app's own.
    let page = path.ends_with(".html") || !path.rsplit('/').next().unwrap_or_default().contains('.');
    if !manifest && !page {
        return next.run(request).await;
    }
    // The build's tag says nothing of the brand: such a page is always sent whole.
    for name in [header::IF_NONE_MATCH, header::IF_MODIFIED_SINCE, header::RANGE] {
        request.headers_mut().remove(name);
    }
    let response = next.run(request).await;
    let kind = response.headers().get(header::CONTENT_TYPE).and_then(|kind| kind.to_str().ok()).unwrap_or_default();
    if response.status() != StatusCode::OK || !(manifest || kind.starts_with("text/html")) {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(body) = to_bytes(body, MAX_PAGE).await else {
        tracing::error!("a page of the login UI or the web app is too large for a brand");
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    for name in [header::ETAG, header::LAST_MODIFIED, header::CONTENT_LENGTH, header::ACCEPT_RANGES] {
        parts.headers.remove(name);
    }
    // The answer to HEAD has no body to rewrite.
    let body = match (body.is_empty(), manifest) {
        (true, _) => Body::empty(),
        (false, true) => brand.manifest(&body).map_or_else(|| Body::from(body), Body::from),
        (false, false) => Body::from(brand.page(&String::from_utf8_lossy(&body))),
    };
    Response::from_parts(parts, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SVG: &str = "<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>";

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut data = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        data.extend(width.to_be_bytes());
        data.extend(height.to_be_bytes());
        data
    }

    #[test]
    fn a_name_is_a_line_of_text() {
        assert_eq!(Brand::new("  Musikschule Süd ").unwrap().name(), "Musikschule Süd");
        for name in ["", "  ", "a\r\nBcc: b@c.example", &"x".repeat(65)] {
            assert_eq!(Brand::new(name), Err(BrandError::Name), "{name:?}");
        }
    }

    #[test]
    fn a_picture_is_what_it_is_not_what_it_is_called() {
        let brand = || Brand::new("x").unwrap();
        assert!(brand().logo(SVG, png(300, 80)).is_ok());
        for other in ["", "svg", "{\"<svg\":1}", "GIF89a", "<html><body>hello</body></html>"] {
            assert_eq!(brand().icon(other.to_owned()), Err(BrandError::Picture("the icon")), "{other}");
        }
        assert_eq!(brand().icon(png(0, 5)), Err(BrandError::Picture("the icon")));
        assert_eq!(brand().icon(b"\x89PNG\r\n\x1a\n".to_vec()), Err(BrandError::Picture("the icon")));
        let large = format!("{SVG}{}", " ".repeat(MAX_PICTURE));
        assert_eq!(brand().logo(SVG, large), Err(BrandError::TooLarge("the logo for a dark ground")));
    }

    #[test]
    fn an_accent_is_a_colour_that_can_be_read() {
        let brand = || Brand::new("x").unwrap();
        // kernoid's own, and black and white at the ends.
        for (light, dark) in [("#0f7f52", "#3ddc97"), ("#000000", "#FFFFFF")] {
            assert!(brand().accent(light, dark).is_ok(), "{light} {dark}");
        }
        for wrong in ["red", "#fff", "0f7f52", "#0f7f5g", "#0f7f521", "#+f7f52", "#0f7f52;}", "#äöü"] {
            assert_eq!(brand().accent(wrong, "#ffffff"), Err(BrandError::Color(wrong.to_owned())), "{wrong}");
        }
        for (light, dark, theme) in [("#ffd400", "#ffd400", "light"), ("#1a1a80", "#1a1a80", "dark")] {
            let error = brand().accent(light, dark).unwrap_err();
            assert!(matches!(&error, BrandError::Contrast { theme: at, .. } if *at == theme), "{error}");
            assert!(error.to_string().contains("4.5:1"), "{error}");
        }
        let (black, white) = (Color([0; 3]), Color([255; 3]));
        assert!((black.contrast(white) - 21.0).abs() < 1e-9);
        // What is read on the grounds has text that is read on it: white in light, the dark ground in dark.
        for value in 0..=u8::MAX {
            for color in [Color([value; 3]), Color([value, 0, 0]), Color([0, value, 0]), Color([0, 0, value])] {
                if color.readable_on(LIGHT_GROUND, "light").is_ok() {
                    assert!(color.contrast(white) >= CONTRAST, "{color}");
                }
                if color.readable_on(DARK_GROUND, "dark").is_ok() {
                    assert!(color.contrast(Color([0x0b, 0x0d, 0x10])) >= CONTRAST, "{color}");
                }
            }
        }
    }

    #[test]
    fn a_page_gets_the_brand_and_nothing_inline() {
        let page = "<html><head><title>Log in – kernoid</title><link rel=\"icon\" href=\"/login/favicon.svg\">\
                    <link rel=\"apple-touch-icon\" href=\"/a.png\"><link rel=\"stylesheet\" href=\"/login/assets/x.css\">\
                    </head><body>kernoid</body></html>";
        let brand = Brand::new("A \"B\" <script>").unwrap().logo(SVG, SVG).unwrap();
        let dressed = brand.page(page);
        let name = "A &quot;B&quot; &lt;script&gt;";
        assert!(dressed.contains(&format!("<title>Log in – {name}</title>")), "{dressed}");
        assert!(dressed.contains(&format!("<meta name=\"kernoid-brand\" content=\"{name}\" data-logo>")), "{dressed}");
        assert!(!dressed.contains("<script") && !dressed.contains("<style") && !dressed.contains("style=\""));
        assert!(!dressed.contains("favicon.svg") && !dressed.contains("/a.png"), "{dressed}");
        // After the page's own style sheet, over which it goes.
        assert!(dressed.find("x.css") < dressed.find("/login/brand/style.css"), "{dressed}");
        assert!(dressed.contains("<body>kernoid</body>"), "{dressed}");
        // No icon at all is said, too.
        assert!(Brand::new("x").unwrap().page(page).contains("<link rel=\"icon\" href=\"data:,\">"));
    }

    #[test]
    fn a_manifest_names_the_program_and_its_icon() {
        let brand = Brand::new("Notes").unwrap().icon(png(256, 256)).unwrap();
        let manifest = brand.manifest(br#"{"name":"kernoid","short_name":"kernoid","scope":"/app/","icons":[1]}"#);
        let manifest: serde_json::Value = serde_json::from_slice(&manifest.unwrap()).unwrap();
        let icons = serde_json::json!([{ "src": "/login/brand/icon", "sizes": "256x256", "type": "image/png" }]);
        assert_eq!(
            manifest,
            serde_json::json!({ "name": "Notes", "short_name": "Notes", "scope": "/app/", "icons": icons })
        );
    }

    #[test]
    fn mail_has_the_logo_only_as_a_png() {
        let brand = Brand::new("Notes").unwrap().accent("#0f7f52", "#3ddc97").unwrap();
        assert_eq!(brand.clone().logo(SVG, SVG).unwrap().letterhead().logo, None);
        let head = brand.logo(png(3, 1), SVG).unwrap().letterhead();
        assert_eq!((head.logo, head.accent.as_deref()), (Some(png(3, 1)), Some("#0f7f52")));
    }
}

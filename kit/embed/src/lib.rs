// SPDX-License-Identifier: MIT
#![doc = include_str!("../README.md")]

pub mod build;
#[cfg(feature = "axum")]
mod web;

#[cfg(feature = "axum")]
pub use web::Web;

/// The folder that [`build::folder`] embedded under this name: an expression for a `static` or `const` of type
/// [`Folder`].
#[macro_export]
macro_rules! folder {
    ($name:literal) => {
        include!(concat!(env!("OUT_DIR"), "/embedded-", $name, ".rs"))
    };
}

/// An embedded file.
#[derive(Clone, Copy)]
pub struct File {
    path: &'static str,
    data: &'static [u8],
    etag: &'static str,
}

impl File {
    /// A file as the build script writes it; by hand for tests. `etag` is an entity tag with its quotes.
    pub const fn new(path: &'static str, data: &'static [u8], etag: &'static str) -> Self {
        Self { path, data, etag }
    }

    /// Its path in the folder, with `/`: `assets/app-1234.js`.
    pub const fn path(&self) -> &'static str {
        self.path
    }

    /// Its content.
    pub const fn data(&self) -> &'static [u8] {
        self.data
    }

    /// Its entity tag for HTTP, with the quotes; another content has another one.
    pub const fn etag(&self) -> &'static str {
        self.etag
    }

    /// Its media type, by its extension.
    pub fn media_type(&self) -> &'static str {
        media_type(self.path)
    }
}

impl std::fmt::Debug for File {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("File").field("path", &self.path).field("size", &self.data.len()).finish_non_exhaustive()
    }
}

/// An embedded folder: its files, with everything below it. Empty if it was not there when the program was built.
#[derive(Debug, Clone, Copy)]
pub struct Folder {
    files: &'static [File],
}

impl Folder {
    /// A folder of these files, which have to be sorted by their path. [`folder!`] makes one from a real folder.
    pub const fn new(files: &'static [File]) -> Self {
        Self { files }
    }

    /// The file with exactly this path: no `/` in front.
    pub fn get(&self, path: &str) -> Option<&'static File> {
        self.files.binary_search_by(|file| file.path.cmp(path)).ok().map(|index| &self.files[index])
    }

    /// Its files, sorted by their path.
    pub fn iter(&self) -> std::slice::Iter<'static, File> {
        self.files.iter()
    }

    /// Whether it has no files.
    pub const fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

impl IntoIterator for &Folder {
    type Item = &'static File;
    type IntoIter = std::slice::Iter<'static, File>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// The media type of a file by its extension – the kinds a built web app holds; `application/octet-stream` for others.
/// Text is UTF-8 (`text/html; charset=utf-8`), as a built web app's is.
pub fn media_type(path: &str) -> &'static str {
    let extension = path.rsplit_once('.').map(|(_, extension)| extension.to_ascii_lowercase()).unwrap_or_default();
    match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_found_by_their_path_and_typed_by_their_extension() {
        static FILES: Folder =
            Folder::new(&[File::new("assets/a.js", b"1", "\"1\""), File::new("index.html", b"2", "\"2\"")]);
        assert_eq!(FILES.get("index.html").map(File::data), Some(&b"2"[..]));
        assert_eq!(FILES.get("assets/a.js").map(File::media_type), Some("text/javascript; charset=utf-8"));
        for path in ["", "assets", "/index.html", "INDEX.HTML"] {
            assert!(FILES.get(path).is_none(), "{path}");
        }
        assert_eq!(FILES.iter().count(), 2);
        assert!(!FILES.is_empty() && Folder::new(&[]).is_empty());
        assert_eq!(media_type("assets/x.WOFF2"), "font/woff2");
        assert_eq!(media_type("manifest.webmanifest"), "application/manifest+json");
        assert_eq!(media_type("LICENSE"), "application/octet-stream");
    }
}

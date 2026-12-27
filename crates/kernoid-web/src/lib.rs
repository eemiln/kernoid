// SPDX-License-Identifier: AGPL-3.0-or-later
//! kernoid's login UI and web app (`web/login`, `web/app`), built, as folders embedded by the kit's `kernoid-embed`
//! (`build.rs`) – so the binary is rebuilt when a file changes. A folder is empty when there was no build (a
//! `cargo build` without `pnpm build` in `web/`); kernoid-server then answers 404 at `/login` and `/app`.

pub use kernoid_embed::Folder;

/// The login UI (`web/login`), served at `/login`.
pub static LOGIN_UI: Folder = kernoid_embed::folder!("login");

/// The web app (`web/app`), served at `/app`.
pub static WEB_APP: Folder = kernoid_embed::folder!("app");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_are_sorted_for_a_binary_search() {
        for folder in [LOGIN_UI, WEB_APP] {
            let paths: Vec<&str> = folder.iter().map(|file| file.path()).collect();
            assert!(paths.windows(2).all(|pair| pair[0] < pair[1]));
            assert!(paths.iter().all(|path| !path.starts_with('/') && !path.contains('\\')));
            assert!(paths.iter().all(|path| folder.get(path).is_some()));
        }
    }
}

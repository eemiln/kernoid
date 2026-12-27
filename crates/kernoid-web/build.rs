// SPDX-License-Identifier: AGPL-3.0-or-later
//! Embeds the two builds. In the repository a build comes from `web/<name>/dist` (`pnpm build`); in the package on
//! crates.io, which has no `web/`, from the copy in `dist/<name>`. Without either the folder is empty.

use std::path::Path;

fn main() {
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").expect("set by Cargo");
    for name in ["login", "app"] {
        // The repository: crates/kernoid-web next to web/<name>, the sources of the build.
        let sources = Path::new("../../web").join(name);
        let in_repository = Path::new(&manifest).join(&sources).join("package.json").is_file();
        let build = if in_repository { sources.join("dist") } else { Path::new("dist").join(name) };
        kernoid_embed::build::folder(name, build);
    }
}

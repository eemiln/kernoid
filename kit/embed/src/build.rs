// SPDX-License-Identifier: MIT
//! For the build script: writes the table of a folder's files, each taken with `include_bytes!`, to where
//! [`folder!`](crate::folder!) finds it.

use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

/// Embeds the folder at `path` – relative to the crate – under `name`, for `kernoid_embed::folder!(name)`. A folder that
/// is not there is embedded empty, with a warning. Cargo runs the build script again when something in it changes.
///
/// # Panics
///
/// Outside a build script, and when the folder cannot be read: the build then stops with the reason.
pub fn folder(name: &str, path: impl AsRef<Path>) {
    let variable = |name: &str| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name}: set by Cargo")));
    let directory = variable("CARGO_MANIFEST_DIR").join(path);
    // A directory is watched with everything in it; one that does not exist yet, through its parent.
    if directory.is_dir() {
        println!("cargo::rerun-if-changed={}", directory.display());
    } else {
        println!("cargo::warning=nothing to embed as `{name}`: {} is not there (not built yet?)", directory.display());
        if let Some(parent) = directory.parent().filter(|parent| parent.is_dir()) {
            println!("cargo::rerun-if-changed={}", parent.display());
        }
    }
    let code = table(&directory).unwrap_or_else(|e| panic!("embedding {}: {e}", directory.display()));
    let target = variable("OUT_DIR").join(format!("embedded-{name}.rs"));
    if fs::read_to_string(&target).ok().as_deref() != Some(code.as_str()) {
        fs::write(&target, code).unwrap_or_else(|e| panic!("writing {}: {e}", target.display()));
    }
}

/// The expression of a [`Folder`](crate::Folder) with the files of `directory`.
fn table(directory: &Path) -> std::io::Result<String> {
    let mut files = Vec::new();
    if directory.is_dir() {
        collect(directory, "", &mut files)?;
    }
    files.sort();
    let mut code = String::from("::kernoid_embed::Folder::new(&[\n");
    for (path, file) in files {
        let etag = format!("\"{:032x}\"", hash(&fs::read(&file)?));
        let file = file.to_str().ok_or_else(|| std::io::Error::other(format!("{} is not UTF-8", file.display())))?;
        let _ = writeln!(code, "    ::kernoid_embed::File::new({path:?}, include_bytes!({file:?}), {etag:?}),");
    }
    code.push_str("])\n");
    Ok(code)
}

/// Every file below `directory`, with its path from the root (with `/`, as in URLs); hidden ones are left out.
fn collect(directory: &Path, prefix: &str, files: &mut Vec<(String, PathBuf)>) -> std::io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            collect(&path, &format!("{prefix}{name}/"), files)?;
        } else {
            files.push((format!("{prefix}{name}"), path));
        }
    }
    Ok(())
}

/// FNV-1a with 128 bits: tells one build's file from the next one's. Not for anything an attacker chooses.
fn hash(data: &[u8]) -> u128 {
    data.iter().fold(0x6c62_272e_07bb_0142_62b8_2175_6295_c58d, |hash, byte| {
        (hash ^ u128::from(*byte)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new directory below the system's for temporary files, removed at the end.
    struct Temporary(PathBuf);

    impl Temporary {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("kernoid-embed-{name}-{}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Temporary {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_table_has_every_file_sorted_by_its_path() {
        let root = Temporary::new("table");
        for (path, content) in
            [("index.html", "page"), ("a/b/c.js", "1"), ("a.css", "2"), (".DS_Store", "x"), (".git/x", "x")]
        {
            let file = root.0.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        let code = table(&root.0).unwrap();
        let entry = |path: &str, content: &str| {
            let file = root.0.join(path);
            let etag = format!("\"{:032x}\"", hash(content.as_bytes()));
            format!(
                "    ::kernoid_embed::File::new({path:?}, include_bytes!({:?}), {etag:?}),\n",
                file.to_str().unwrap()
            )
        };
        // As strings are sorted, which the search relies on: `.` before `/`.
        let entries = [entry("a.css", "2"), entry("a/b/c.js", "1"), entry("index.html", "page")].concat();
        assert_eq!(code, format!("::kernoid_embed::Folder::new(&[\n{entries}])\n"));
    }

    #[test]
    fn a_folder_that_is_not_there_is_empty() {
        let root = Temporary::new("missing");
        assert_eq!(table(&root.0.join("web")).unwrap(), "::kernoid_embed::Folder::new(&[\n])\n");
    }

    /// The test vectors of the FNV reference code.
    #[test]
    fn the_hash_is_fnv_1a() {
        assert_eq!(hash(b""), 0x6c62272e07bb014262b821756295c58d);
        assert_eq!(hash(b"a"), 0xd228cb696f1a8caf78912b704e4a8964);
        assert_eq!(hash(b"foobar"), 0x343e1662793c64bf6f0d3597ba446f18);
    }
}

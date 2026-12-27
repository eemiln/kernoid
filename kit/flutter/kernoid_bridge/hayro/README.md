<!-- SPDX-License-Identifier: MIT -->
# hayro, with changes of ours

[hayro](https://github.com/LaurenzV/hayro) by Laurenz Stampfl and the hayro authors draws PDFs, in Rust alone. The bridge draws
with it what `kernoid_files` shows (`../rust/src/pdf.rs`). Four of its crates are copies here, as they needed changes that
hayro does not have; all others come from crates.io as they are.

| | |
|---|---|
| Origin | `hayro`, `hayro-interpret` and `hayro-syntax` 0.10.0, `hayro-font` 0.6.0 from crates.io (hayro's commit `3edadef18b22fa36c9e836306beac99282fa1ff7`) |
| What is here | `src` and `assets` of each, and a `Cargo.toml` of our own; no tests, examples or tools |
| Licence | `Apache-2.0 OR MIT` ([LICENSE-APACHE](LICENSE-APACHE), [LICENSE-MIT](LICENSE-MIT)), our changes alike; the Foxit fonts in `hayro-font/assets` BSD-3-Clause, the colour profiles in `hayro-interpret/assets` CC0-1.0 |
| Published | never: `publish = false`. The bridge comes from git, and the paths work there, too |

## The changes

Each place has a comment that begins with `kernoid:`. `./update.sh diff` shows all of them. They are tested in
`../rust/src/pdf/tests.rs`.

| Topic | Files | At hayro |
|---|---|---|
| **Limits:** time, memory and cancelling. A budget for the thread that draws, asked before memory is taken and between steps; what drawing costs in the end is estimated before it begins | new: `hayro-syntax/src/budget.rs`, `hayro/src/cost.rs`; checks in `hayro-syntax` (`filter/*`, `page.rs`, `xref.rs`, `object/array.rs`), `hayro-interpret` (`encode.rs`, `function/type0.rs`, `function_shading.rs`, `mesh.rs`, `shading.rs`, `pattern.rs`, `font/type3.rs`, `interpret/mod.rs`, `x_object/decode/mod.rs`, `x_object/form.rs`) and `hayro` (`glyph.rs`, `image.rs`, `lib.rs`, `mask.rs`, `paint.rs`, `path.rs`, `tiling.rs`) | – |
| **Pixels into memory that is there:** `render_to` | `hayro/src/lib.rs` | – |
| **Large scans** (CCITT, from 64 million pixels) are read at twice the size that is needed, each pixel the mean of its area | `hayro-syntax/src/filter/ccitt.rs` | issue [1925](https://github.com/LaurenzV/hayro/issues/1925) is about the same memory |
| **Sizes** that are over a whole number only by a rounding error are not rounded up | `hayro/src/image.rs` (`draw_image`) | – |
| **Groups** that are neither isolated nor knockout groups see the page behind them, so that a marker does not hide the text | `hayro/src/lib.rs`, `hayro-interpret/src/x_object/image.rs` | [PR 2216](https://github.com/LaurenzV/hayro/pull/2216) |
| **Layers by expression** (`VE`), membership dictionaries in place, layers of annotations | `hayro-interpret/src/ocg.rs`, `hayro-interpret/src/interpret/mod.rs` | PRs [1691](https://github.com/LaurenzV/hayro/pull/1691) and [1740](https://github.com/LaurenzV/hayro/pull/1740) |
| **Layers by usage** (`AS`): on only if all categories in all dictionaries say so (ISO 32000-1, 8.11.4.4) | `hayro-interpret/src/ocg.rs` (`apply_usage`) | – |
| **Annotations without an appearance:** a callback that makes one up; what it draws is in `../rust/src/pdf/appearance.rs` | `hayro-interpret/src/interpret/mod.rs` | – |
| **Characters that a font standing in lacks** are missing, not other ones | `hayro-font/src/cid.rs` | – |
| **A clip without an area** hides everything instead of upsetting the order of clips | `hayro/src/clip.rs` | – |

## A new version of hayro

```sh
./update.sh to 0.11.0 0.7.0   # hayro, hayro-interpret and hayro-syntax; hayro-font
```

It gets the old and the new sources with cargo, puts our changes on the new ones and marks what does not fit. Then:

1. Drop from the table what hayro has taken over, and its change.
2. Set the versions in the four `Cargo.toml` and compare their dependencies with the published manifests.
3. `cargo test` in `../rust`, and look at some files, malicious ones only with a limit on memory.
4. This file's origin, `dependencies.toml` and the changelog.

`./update.sh to 0.10.0 0.6.0` puts the changes on the sources they were made for: afterwards `git diff` has to be empty.

## In published crates

A crate on crates.io cannot depend on a path. For a published crate, such as one of aktujo's, either hayro has taken over
the changes it needs, or these four are published under names of our own (`[lib] name = "hayro_syntax"` keeps the code as it
is, `package = "…"` in the dependency), with our names in place of theirs in all four, and the bridge uses them, too, so
that an app does not hold hayro twice. The budget and the limits around it (`Document` in `../rust/src/pdf.rs`)
need nothing of the bridge and could move to a crate of the kit.

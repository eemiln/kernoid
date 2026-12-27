<!-- SPDX-License-Identifier: MIT -->
# kernoid-runtime

What every program needs to run, each part a feature and none on by default. kernoid's own programs are built with it.
It is not an async runtime: `serve` runs on tokio.

| Feature | Holds |
|---|---|
| `cli` | the command line of a program: `kernoid_runtime::commands! {}` around enums and structs makes them readable from arguments and environment variables, with help, suggestions for mistyped names and exit codes – no procedural macro, no dependency |
| `error` | any error, with context added on its way up (`Context`, `bail!`, `ensure!`, `format_err!`) – no dependency |
| `read` | settings from a TOML file, overridden by environment variables of any prefix (`read`, `text_of`); brings `secret` |
| `secret` | `Secret`, a setting that does not appear in logs |
| `logging` | a `tracing` subscriber: spans with their fields, a filter of targets and levels (`RUST_LOG`), lines as text or JSON, records of the `log` crate, hooks for exporters |
| `net` | `IpNet`, a network such as `10.0.0.0/8` or `fd00::/8`: read from settings, asked whether an address lies in it – IPv4 in IPv6 (`::ffff:10.1.2.3`) included |
| `system` | the user's folders – `home_dir`, `data_dir`, `config_dir`, `cache_dir` – and `host_name` |
| `terminal` | `terminal::read_hidden`: asks for a password without showing it, on Unix; the echo is back on after Ctrl+C and errors, too, and what was typed is overwritten in memory |
| `block-on` | `block_on`: waits for a future without an async runtime – no dependency |
| `serve` | HTTP/1.1 and HTTP/2, plain or over TLS: a listener with bounded connections and an orderly end, the client's address behind trusted proxies, what one address may ask, certificates from files that are renewed |

```rust
use kernoid_runtime::{Secret, error};

#[derive(serde::Deserialize)]
struct Settings {
    listen: String,
    password: Secret,
}

fn main() -> error::Result<()> {
    // `NOTES__PASSWORD` overrides `password`.
    let settings: Settings = kernoid_runtime::read("listen = '[::]:8080'", std::env::vars(), "NOTES__")?;
    println!("{} {:?}", settings.listen, settings.password);
    Ok(())
}
```

In kernoid's kit: MIT ([LICENSE](LICENSE)), so that programs under any licence may use it; kernoid's server is AGPL-3.0.
It depends on no other crate of kernoid.

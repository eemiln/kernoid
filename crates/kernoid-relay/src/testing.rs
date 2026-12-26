// SPDX-License-Identifier: AGPL-3.0-or-later
//! A relay for the tests of programs that keep spaces: this one, alone, in memory, on a free port of this machine. It
//! runs on a thread of its own until the process ends, so that tests need neither a server nor an async runtime.
//!
//! ```
//! // The program's own scheme, `kernoid_crypt::Domain::scheme`.
//! let address = kernoid_relay::testing::start("notes");
//! assert!(address.starts_with("http://127.0.0.1:") && address.ends_with("/relay/notes"));
//! ```
//!
//! Only ever a development dependency: it takes this crate – AGPL – into the tests, not into what is published.

use std::{
    sync::{Arc, mpsc},
    thread,
};

use axum::http::{Extensions, HeaderMap};
use kernoid_db::{Db, sqlite::SqliteDb};
use uuid::Uuid;

use crate::{BoxFuture, FOUNDER_HEADER, Founder, Founders, Relay};

/// The variable with the address of a relay that runs elsewhere – a whole kernoid –, for [`start`]: with the program's
/// scheme, as `start` gives it (`https://kernoid.example.org/relay/notes`). Anyone must be allowed to found spaces there.
pub const ELSEWHERE: &str = "KERNOID_TEST_RELAY";

/// Who may found a space: with this key alone, or – as the relay is open for them – anyone.
#[derive(Debug)]
struct Key(Option<String>);

impl Founders for Key {
    fn founder<'a>(&'a self, _: &'a Extensions, headers: &'a HeaderMap) -> BoxFuture<'a, Option<Founder>> {
        let given = headers.get(FOUNDER_HEADER);
        let valid = self.0.as_ref().is_some_and(|key| given.is_some_and(|given| given == key));
        Box::pin(std::future::ready(valid.then_some(Founder { tenant: Uuid::nil(), account: Uuid::nil() })))
    }
}

/// Starts a relay where anyone may found a space of the program `scheme`, and gives the address its spaces are
/// synchronised through. The address in [`ELSEWHERE`], if there is one, is given instead.
///
/// # Panics
///
/// When it cannot be started.
pub fn start(scheme: &str) -> String {
    match std::env::var(ELSEWHERE) {
        Ok(address) if !address.is_empty() => address,
        _ => run(scheme, None),
    }
}

/// Like [`start`], always in this process, but spaces are founded with `key` alone (in the header [`FOUNDER_HEADER`]).
///
/// # Panics
///
/// When it cannot be started.
pub fn start_with_key(scheme: &str, key: &str) -> String {
    run(scheme, Some(key.to_owned()))
}

fn run(scheme: &str, key: Option<String>) -> String {
    let (ready, address) = mpsc::channel();
    let domains = [scheme.to_owned()];
    thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        runtime.block_on(async move {
            let db: Db = SqliteDb::in_memory().await.expect("a database in memory").into();
            crate::migrate(&db).await.expect("the relay's tables");
            let open_for = key.is_none().then_some(Uuid::nil());
            let relay = Relay::alone(db, &domains, open_for, Arc::new(Key(key)));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a free port");
            ready.send(listener.local_addr().expect("its address")).expect("the test waits");
            axum::serve(listener, crate::router(relay)).await.expect("the relay runs");
        });
    });
    let address = address.recv().expect("the relay started");
    format!("http://{address}/relay/{scheme}")
}

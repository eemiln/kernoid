// SPDX-License-Identifier: MIT
//! The client for programs without an async runtime (feature `blocking`): the same requests and answers, and each call
//! waits.
//!
//! ```no_run
//! use std::{io::Read, time::Duration};
//!
//! # fn example(mut file: std::fs::File, cancelled: impl Fn() -> bool) -> Result<(), Box<dyn std::error::Error>> {
//! let client = kernoid_http::Client::builder().read_timeout(Duration::from_secs(30)).redirects(5);
//! let client = kernoid_http::blocking::Client::new(client.build()?)?;
//! // The rest of a download, with its progress.
//! let mut have = file.metadata()?.len();
//! let answer = client.get("https://example.org/image").header("range", format!("bytes={have}-")).send()?;
//! let mut answer = answer.error_for_status()?;
//! let all = answer.content_length().map(|rest| have + rest);
//! while let Some(piece) = answer.chunk()? {
//!     std::io::Write::write_all(&mut file, &piece)?;
//!     have += piece.len() as u64;
//!     eprintln!("{have} of {all:?}");
//!     if cancelled() {
//!         break; // Dropping the answer closes the connection.
//!     }
//! }
//! # Ok(()) }
//! ```
//!
//! For threads that may wait. Called on a worker of an async runtime it panics, as tokio's `block_on` does: use
//! [`crate::Client`] there.

use std::{
    io::{self, Read},
    sync::Arc,
};

use bytes::Bytes;
use tokio::runtime::{Builder, Runtime};

use crate::{Body, Headers, IntoUrl, Kind, Method, Result, Status};

/// Runs the requests while a call waits; between calls it stands still, without a thread of its own.
#[derive(Debug)]
struct Engine(Option<Runtime>);

impl Engine {
    fn runtime(&self) -> &Runtime {
        self.0.as_ref().expect("there until it is dropped")
    }
}

/// Dropped in an async context, too, where a runtime may not wait for its threads.
impl Drop for Engine {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// An HTTP client whose calls wait. Cheap to clone; the clones share their connections, and may be used on several
/// threads at once.
#[derive(Debug, Clone)]
pub struct Client {
    client: crate::Client,
    engine: Arc<Engine>,
}

impl Client {
    /// A waiting client with the settings of `client` ([`Client::builder`](crate::Client::builder)). Fails if the
    /// system gives no more files.
    pub fn new(client: crate::Client) -> io::Result<Self> {
        let runtime = Builder::new_current_thread().enable_io().enable_time().build()?;
        Ok(Self { client, engine: Arc::new(Engine(Some(runtime))) })
    }

    /// A request of any method.
    pub fn request(&self, method: Method, url: impl IntoUrl) -> RequestBuilder {
        RequestBuilder { request: self.client.request(method, url), engine: self.engine.clone() }
    }

    pub fn get(&self, url: impl IntoUrl) -> RequestBuilder {
        self.request(Method::GET, url)
    }

    pub fn head(&self, url: impl IntoUrl) -> RequestBuilder {
        self.request(Method::HEAD, url)
    }

    pub fn post(&self, url: impl IntoUrl) -> RequestBuilder {
        self.request(Method::POST, url)
    }

    pub fn put(&self, url: impl IntoUrl) -> RequestBuilder {
        self.request(Method::PUT, url)
    }

    pub fn patch(&self, url: impl IntoUrl) -> RequestBuilder {
        self.request(Method::PATCH, url)
    }

    pub fn delete(&self, url: impl IntoUrl) -> RequestBuilder {
        self.request(Method::DELETE, url)
    }
}

/// A request being put together, as [`crate::RequestBuilder`].
#[derive(Debug)]
#[must_use = "a request is sent by `send`"]
pub struct RequestBuilder {
    request: crate::RequestBuilder,
    engine: Arc<Engine>,
}

impl RequestBuilder {
    fn with(self, change: impl FnOnce(crate::RequestBuilder) -> crate::RequestBuilder) -> Self {
        Self { request: change(self.request), engine: self.engine }
    }

    /// Adds a header field; see [`crate::RequestBuilder::header`].
    pub fn header(self, name: &str, value: impl AsRef<str>) -> Self {
        self.with(|request| request.header(name, value))
    }

    /// `Authorization: Bearer`.
    pub fn bearer_auth(self, token: impl AsRef<str>) -> Self {
        self.with(|request| request.bearer_auth(token))
    }

    /// `Authorization: Basic`.
    pub fn basic_auth(self, user: &str, password: &str) -> Self {
        self.with(|request| request.basic_auth(user, password))
    }

    pub fn body(self, body: impl Into<Body>) -> Self {
        self.with(|request| request.body(body))
    }

    /// A body of `application/x-www-form-urlencoded` pairs.
    pub fn form<K: AsRef<str>, V: AsRef<str>>(self, pairs: &[(K, V)]) -> Self {
        self.with(|request| request.form(pairs))
    }

    /// A JSON body.
    #[cfg(feature = "json")]
    pub fn json(self, value: &(impl serde::Serialize + ?Sized)) -> Self {
        self.with(|request| request.json(value))
    }

    /// Sends the request and waits for the head of the answer.
    pub fn send(self) -> Result<Response> {
        let answer = self.engine.runtime().block_on(self.request.send())?;
        Ok(Response { answer: Some(answer), rest: Bytes::new(), engine: self.engine })
    }
}

/// An answer, as [`crate::Response`]; its body is read by [`chunk`](Self::chunk), as a [`Read`], or in one go. Dropped
/// before its end, the connection is closed.
#[derive(Debug)]
pub struct Response {
    /// There until the body is taken whole.
    answer: Option<crate::Response>,
    /// What [`Read`] was given and has not handed on.
    rest: Bytes,
    engine: Arc<Engine>,
}

impl Response {
    fn answer(&self) -> &crate::Response {
        self.answer.as_ref().expect("there until the body is taken")
    }

    fn whole(&mut self) -> crate::Response {
        self.answer.take().expect("there until the body is taken")
    }

    pub fn status(&self) -> Status {
        self.answer().status()
    }

    pub fn headers(&self) -> &Headers {
        self.answer().headers()
    }

    /// The length of the body that comes, if the server said it.
    pub fn content_length(&self) -> Option<u64> {
        self.answer().content_length()
    }

    /// This answer, or an error if its status is 4xx or 5xx.
    pub fn error_for_status(mut self) -> Result<Self> {
        self.answer = Some(self.whole().error_for_status()?);
        Ok(self)
    }

    /// The next piece of the body, as the server sends it; `None` at its end. A body that breaks off before its end
    /// is an error, never a short body.
    pub fn chunk(&mut self) -> Result<Option<Bytes>> {
        if !self.rest.is_empty() {
            return Ok(Some(std::mem::take(&mut self.rest)));
        }
        let answer = self.answer.as_mut().expect("there until the body is taken");
        self.engine.runtime().block_on(answer.chunk())
    }

    /// The whole body, of at most `limit` bytes; a longer one fails as soon as that is known.
    pub fn bytes(mut self, limit: usize) -> Result<Bytes> {
        let answer = self.whole();
        self.engine.runtime().block_on(answer.bytes(limit))
    }

    /// The whole body as text, which must be UTF-8.
    pub fn text(mut self, limit: usize) -> Result<String> {
        let answer = self.whole();
        self.engine.runtime().block_on(answer.text(limit))
    }

    /// The whole body as text, with `\u{fffd}` for what is not UTF-8.
    pub fn text_lossy(mut self, limit: usize) -> Result<String> {
        let answer = self.whole();
        self.engine.runtime().block_on(answer.text_lossy(limit))
    }

    /// The whole body as JSON.
    #[cfg(feature = "json")]
    pub fn json<T: serde::de::DeserializeOwned>(mut self, limit: usize) -> Result<T> {
        let answer = self.whole();
        self.engine.runtime().block_on(answer.json(limit))
    }
}

/// An answer not read whose end has come already gives its connection back; that needs the runtime.
impl Drop for Response {
    fn drop(&mut self) {
        let _entered = self.engine.runtime().enter();
        drop(self.answer.take());
    }
}

impl Read for Response {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        while self.rest.is_empty() {
            match self.chunk() {
                Ok(Some(piece)) => self.rest = piece,
                Ok(None) => return Ok(0),
                Err(error) => {
                    let kind =
                        if error.kind() == Kind::Timeout { io::ErrorKind::TimedOut } else { io::ErrorKind::Other };
                    return Err(io::Error::new(kind, error));
                }
            }
        }
        let length = buffer.len().min(self.rest.len());
        buffer[..length].copy_from_slice(&self.rest.split_to(length));
        Ok(length)
    }
}

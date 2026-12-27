// SPDX-License-Identifier: MIT
//! A system without root certificates, as a small container is: a client all the same, for plain HTTP, and HTTPS that
//! fails. In a process of its own, whose environment says that there are none; on macOS and Windows the system itself
//! checks certificates, and there always is a trust store.
#![cfg(all(target_os = "linux", feature = "blocking"))]

use std::{
    io::{Read, Write},
    net::TcpListener,
    process::Command,
};

use kernoid_http::{Client, Kind, blocking};

const INSIDE: &str = "KERNOID_TEST_NO_ROOTS";

#[test]
fn plain_http_without_root_certificates() {
    if std::env::var_os(INSIDE).is_none() {
        let mut again = Command::new(std::env::current_exe().unwrap());
        again.env(INSIDE, "1").env("SSL_CERT_FILE", "/nonexistent").env("SSL_CERT_DIR", "/nonexistent");
        for name in ["HTTP_PROXY", "http_proxy", "HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"] {
            again.env_remove(name);
        }
        assert!(again.status().unwrap().success());
        return;
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n");
        }
    });
    let client = Client::builder().build().unwrap();
    let waiting = blocking::Client::new(client.clone()).unwrap();
    assert_eq!(waiting.get(format!("http://{address}/")).send().unwrap().status().as_u16(), 204);
    let error = waiting.get(format!("https://{address}/")).send().unwrap_err();
    assert!(error.kind() == Kind::Tls && error.to_string().contains("TLS cannot be set up"), "{error}");
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let error = runtime.block_on(client.get(format!("https://{address}/")).send()).unwrap_err();
    assert_eq!(error.kind(), Kind::Tls, "{error}");
}

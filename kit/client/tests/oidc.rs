// SPDX-License-Identifier: MIT
//! Renewing a login: only a server that says so ends it; finishing one: only with the answer to it.

#[allow(dead_code, reason = "the server's helpers serve other tests too")]
mod support;

use kernoid_client::{
    Error, Options,
    oidc::{APP_REDIRECT_URI, Tokens, begin, finish, refresh},
};
use serde_json::json;
use support::{Answer, Server};

#[tokio::test(flavor = "multi_thread")]
async fn only_an_invalid_grant_ends_a_login() {
    let answers = [
        ("grant", 400, json!({ "error": "invalid_grant" }).to_string()),
        // kernoid's own problem, without its database; a proxy's page.
        ("problem", 503, json!({ "type": "about:blank", "status": 503, "detail": "try again" }).to_string()),
        ("proxy", 502, "<html>Bad Gateway</html>".to_owned()),
        ("client", 401, json!({ "error": "invalid_client" }).to_string()),
    ];
    let server = Server::start(move |request| {
        let (_, status, body) = answers.iter().find(|(path, ..)| request.path == format!("/{path}")).unwrap();
        Answer { status: *status, headers: Vec::new(), body: body.clone().into_bytes() }
    });
    let ask = async |path: &str| {
        let tokens = Tokens {
            access_token: "a".into(),
            refresh_token: Some("r".into()),
            expires_at: 0,
            token_endpoint: format!("{}/{path}", server.origin),
            client_id: "c".into(),
            revocation_endpoint: None,
        };
        refresh(&tokens, &Options::default()).await.unwrap_err()
    };
    assert!(matches!(ask("grant").await, Error::Unauthorized));
    assert!(matches!(ask("problem").await, Error::Status(503, Some(detail)) if detail == "try again"));
    assert!(matches!(ask("proxy").await, Error::Status(502, None)));
    assert!(matches!(ask("client").await, Error::Method { kind, .. } if kind == "invalid_client"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_ends_only_with_its_own_answer() {
    for names_issuer in [Some(true), Some(false), None] {
        let server = Server::start(move |request| {
            let origin = format!("http://{}", request.header("host").unwrap());
            let body = match request.path.as_str() {
                "/.well-known/openid-configuration" => {
                    let mut document = json!({
                        "issuer": origin,
                        "authorization_endpoint": format!("{origin}/authorize"),
                        "token_endpoint": format!("{origin}/token"),
                        "kernoid_apps_client_id": "apps",
                    });
                    if let Some(names_issuer) = names_issuer {
                        document["authorization_response_iss_parameter_supported"] = names_issuer.into();
                    }
                    document
                }
                _ => json!({ "access_token": "a", "expires_in": 60 }),
            };
            Answer { status: 200, headers: Vec::new(), body: body.to_string().into_bytes() }
        });
        let options = Options::default();
        let login = begin(&server.origin, APP_REDIRECT_URI, None, &options).await.unwrap();
        let state = url::Url::parse(&login.url)
            .unwrap()
            .query_pairs()
            .find(|(name, _)| name == "state")
            .unwrap()
            .1
            .into_owned();
        let whole = format!("{APP_REDIRECT_URI}?code=c&state={state}&iss={}", server.origin);
        assert_eq!(finish(&login, &whole, &options).await.unwrap().access_token, "a");

        let refused = async |callback: String| match finish(&login, &callback, &options).await {
            Err(Error::Protocol(message)) => message,
            other => panic!("{callback}: {other:?}"),
        };
        let other = format!("{APP_REDIRECT_URI}?code=c&state={state}&iss=https://other.example");
        assert!(refused(other).await.contains("another server"));
        for twice in ["code=d", &format!("state={state}"), &format!("iss={}", server.origin)] {
            assert!(refused(format!("{whole}&{twice}")).await.contains("twice"), "{twice}");
        }
        for without in ["code=c", "error=access_denied"] {
            let callback = format!("{APP_REDIRECT_URI}?{without}&state={state}");
            if names_issuer == Some(true) {
                assert!(refused(callback).await.contains("without saying"));
            } else {
                let answer = finish(&login, &callback, &options).await;
                assert_eq!(answer.is_ok(), without == "code=c", "{answer:?}");
            }
        }
    }
}

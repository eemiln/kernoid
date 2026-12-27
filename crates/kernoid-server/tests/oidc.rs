// SPDX-License-Identifier: AGPL-3.0-or-later
//! OpenID Connect over HTTP, against PostgreSQL; set `DATABASE_URL` as for the other crates' tests. Walks the flow as
//! browser, login UI and application see it.

use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use kernoid_accounts::{Address, DomainName, Identity};
use kernoid_codec::base64::{STANDARD, URL_SAFE_NO_PAD};
use kernoid_config::{Blob, Http};
use kernoid_passport::{
    Oidc,
    application::{ApplicationUpdate, Kind},
};
use kernoid_server::{AppState, router};
use kernoid_store::events::EventStore;
use kernoid_store::{BlobStore, MainKeys, TenantKeys, crypto::Key};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tower::ServiceExt;

const HOST: &str = "login.firma.de";
const PASSWORD: &str = "correct horse battery staple";
const CALLBACK: &str = "https://app.firma.de/callback";
const LOGGED_OUT: &str = "https://app.firma.de/bye";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

struct Setup {
    app: Router,
    client_id: String,
    secret: String,
}

async fn setup(pool: &PgPool) -> Setup {
    let events = EventStore::new(pool.clone());
    let identity = Identity::new(events.clone());
    let main = Key::random().unwrap();
    let oidc = Oidc::new(events, MainKeys::new(main.clone(), Vec::new()), "https");
    let domain = |name: &str| DomainName::parse(name).unwrap();
    let instance = identity.add_instance("Firma", &domain(HOST), "test").await.unwrap();
    let tenant = identity.add_tenant(instance, "Firma", "test").await.unwrap();
    identity.add_tenant_domain(instance, tenant, &domain("firma.de"), "test").await.unwrap();
    identity.trust_tenant_domain(instance, tenant, &domain("firma.de"), "test").await.unwrap();
    let alice =
        identity.add_account(tenant, &Address::parse("alice@firma.de").unwrap(), "Alice", "test").await.unwrap();
    identity.set_password(alice, PASSWORD, "test").await.unwrap();
    let project = identity.add_project(tenant, "Project", "test").await.unwrap();
    let (client, secret) = oidc
        .add_application(tenant, project, "App", Kind::Confidential, &[CALLBACK.into()], &[LOGGED_OUT.into()], "test")
        .await
        .unwrap();
    let keys = Arc::new(TenantKeys::new(pool.clone(), main));
    let state = AppState::new(pool.clone(), BlobStore::from_config(&Blob::Memory, keys).unwrap(), identity, oidc);
    Setup {
        app: router(state, Router::new(), &Http::default()),
        client_id: client.to_string(),
        secret: secret.unwrap(),
    }
}

struct Answer {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Value,
}

async fn send(app: &Router, request: Request<Body>) -> Answer {
    let response = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Answer { status: parts.status, headers: parts.headers, body }
}

fn get(path: &str) -> axum::http::request::Builder {
    Request::get(path).header("host", HOST)
}

fn query(url: &str) -> std::collections::HashMap<String, String> {
    url::Url::parse(url).unwrap().query_pairs().into_owned().collect()
}

fn authorize_path(client_id: &str, redirect: &str) -> String {
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(VERIFIER.as_bytes()));
    let params = kernoid_codec::percent::form::encode([
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", redirect),
        ("scope", "openid email"),
        ("state", "af0ifjsldkj"),
        ("nonce", "n-0S6"),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
    ]);
    format!("/oauth/v2/authorize?{params}")
}

/// Browser and login UI: authorize, log in, finish; returns the code.
async fn code(setup: &Setup) -> String {
    let started = send(&setup.app, get(&authorize_path(&setup.client_id, CALLBACK)).body(Body::empty()).unwrap()).await;
    assert_eq!(started.status, StatusCode::SEE_OTHER);
    let login = started.headers[header::LOCATION].to_str().unwrap().to_owned();
    assert!(login.starts_with("https://login.firma.de/login?authRequest="), "{login}");
    let auth_request = query(&login)["authRequest"].clone();

    let info = send(&setup.app, get(&format!("/v1/auth-requests/{auth_request}")).body(Body::empty()).unwrap()).await;
    assert_eq!((info.status, &info.body["application"]), (StatusCode::OK, &json!("App")));

    let session = send(
        &setup.app,
        Request::post("/v1/sessions")
            .header("host", HOST)
            .header("content-type", "application/json")
            .body(Body::from(json!({ "address": "alice@firma.de", "password": PASSWORD }).to_string()))
            .unwrap(),
    )
    .await;
    let token = session.body["token"].as_str().unwrap();
    let finished = send(
        &setup.app,
        Request::post(format!("/v1/auth-requests/{auth_request}"))
            .header("host", HOST)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(finished.status, StatusCode::OK);
    let callback = finished.body["callback_url"].as_str().unwrap();
    let params = query(callback);
    assert_eq!((params["state"].as_str(), params["iss"].as_str()), ("af0ifjsldkj", "https://login.firma.de"));
    params["code"].clone()
}

fn token_request(setup: &Setup, code: &str, secret: &str) -> Request<Body> {
    let form = kernoid_codec::percent::form::encode([
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", CALLBACK),
        ("code_verifier", VERIFIER),
    ]);
    Request::post("/oauth/v2/token")
        .header("host", HOST)
        .header("content-type", "application/x-www-form-urlencoded")
        .header(header::AUTHORIZATION, format!("Basic {}", STANDARD.encode(format!("{}:{secret}", setup.client_id))))
        .body(Body::from(form))
        .unwrap()
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn discovery_and_keys(pool: PgPool) {
    let setup = setup(&pool).await;
    let configuration = send(&setup.app, get("/.well-known/openid-configuration").body(Body::empty()).unwrap()).await;
    assert_eq!(configuration.status, StatusCode::OK);
    assert_eq!(configuration.body["issuer"], "https://login.firma.de");
    assert_eq!(configuration.body["token_endpoint"], "https://login.firma.de/oauth/v2/token");
    assert_eq!(configuration.body["code_challenge_methods_supported"], json!(["S256"]));
    // The issuer comes from the instance, not from the request.
    let via_alias =
        Request::get("/.well-known/openid-configuration").header("host", "LOGIN.firma.de").body(Body::empty()).unwrap();
    assert_eq!(send(&setup.app, via_alias).await.body["issuer"], "https://login.firma.de");
    let elsewhere =
        Request::get("/.well-known/openid-configuration").header("host", "evil.example").body(Body::empty()).unwrap();
    assert_eq!(send(&setup.app, elsewhere).await.status, StatusCode::NOT_FOUND);

    let keys = send(&setup.app, get("/oauth/v2/keys").body(Body::empty()).unwrap()).await;
    assert_eq!(keys.body["keys"].as_array().unwrap().len(), 1, "the key that signs, before the first login");
    let again = send(&setup.app, get("/oauth/v2/keys").body(Body::empty()).unwrap()).await;
    assert_eq!(again.body, keys.body);
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn the_whole_flow_over_http(pool: PgPool) {
    let setup = setup(&pool).await;
    let code = code(&setup).await;
    let tokens = send(&setup.app, token_request(&setup, &code, &setup.secret)).await;
    assert_eq!(tokens.status, StatusCode::OK);
    assert_eq!(tokens.headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(tokens.body["token_type"], "Bearer");
    let id_token = tokens.body["id_token"].as_str().unwrap();
    let header: Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(id_token.split('.').next().unwrap()).unwrap()).unwrap();
    let keys = send(&setup.app, get("/oauth/v2/keys").body(Body::empty()).unwrap()).await;
    assert_eq!(keys.body["keys"][0]["kid"], header["kid"]);

    let access = tokens.body["access_token"].as_str().unwrap();
    let userinfo = send(
        &setup.app,
        get("/oidc/v1/userinfo").header(header::AUTHORIZATION, format!("Bearer {access}")).body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(userinfo.status, StatusCode::OK);
    assert_eq!(userinfo.body["email"], "alice@firma.de");
    assert!(userinfo.body.get("name").is_none(), "profile was not asked for");

    // The code is used up.
    let again = send(&setup.app, token_request(&setup, &code, &setup.secret)).await;
    assert_eq!((again.status, again.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_grant")));
}

/// OpenID Connect Core 3.1.2.1: the authorization endpoint takes GET and POST.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn an_authorize_request_may_be_posted(pool: PgPool) {
    let setup = setup(&pool).await;
    let path = authorize_path(&setup.client_id, CALLBACK);
    let post = |form: &str| {
        Request::post("/oauth/v2/authorize")
            .header("host", HOST)
            .header("content-type", "application/x-www-form-urlencoded")
            .header("origin", "https://app.firma.de")
            .body(Body::from(form.to_owned()))
            .unwrap()
    };
    let started = send(&setup.app, post(path.split_once('?').unwrap().1)).await;
    assert_eq!(started.status, StatusCode::SEE_OTHER);
    assert!(
        started.headers[header::LOCATION].to_str().unwrap().starts_with("https://login.firma.de/login?authRequest=")
    );
    // A wrong redirect URI is shown, never followed.
    let wrong = authorize_path(&setup.client_id, "https://evil.example/cb");
    let wrong = send(&setup.app, post(wrong.split_once('?').unwrap().1)).await;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST);
    assert!(!wrong.headers.contains_key(header::LOCATION));
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn protocol_errors(pool: PgPool) {
    let setup = setup(&pool).await;
    // A wrong redirect URI is shown, never followed.
    let wrong = send(
        &setup.app,
        get(&authorize_path(&setup.client_id, "https://evil.example/cb")).body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST);
    assert!(wrong.headers.get(header::LOCATION).is_none());
    assert_eq!(wrong.headers["content-type"], "application/problem+json");

    let code = code(&setup).await;
    let bad_secret = send(&setup.app, token_request(&setup, &code, "kcs1.wrong")).await;
    assert_eq!(
        (bad_secret.status, bad_secret.body["error"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("invalid_client"))
    );
    assert_eq!(bad_secret.headers[header::WWW_AUTHENTICATE], "Basic realm=\"kernoid\"");

    let no_token = send(&setup.app, get("/oidc/v1/userinfo").body(Body::empty()).unwrap()).await;
    assert_eq!(no_token.status, StatusCode::UNAUTHORIZED);
    assert_eq!(no_token.headers[header::WWW_AUTHENTICATE], "Bearer error=\"invalid_token\"");

    let unknown = send(&setup.app, get("/v1/auth-requests/ar1.unknown").body(Body::empty()).unwrap()).await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn graphql_finishes_auth_requests(pool: PgPool) {
    let setup = setup(&pool).await;
    let started = send(&setup.app, get(&authorize_path(&setup.client_id, CALLBACK)).body(Body::empty()).unwrap()).await;
    let auth_request = query(started.headers[header::LOCATION].to_str().unwrap())["authRequest"].clone();
    let graphql = |query: String, token: Option<String>| {
        let mut request = Request::post("/graphql").header("host", HOST).header("content-type", "application/json");
        if let Some(token) = token {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        request.body(Body::from(json!({ "query": query }).to_string())).unwrap()
    };
    let login =
        format!(r#"mutation {{ createSession(address: "alice@firma.de", password: "{PASSWORD}") {{ token }} }}"#);
    let token = send(&setup.app, graphql(login, None)).await.body["data"]["createSession"]["token"]
        .as_str()
        .unwrap()
        .to_owned();
    let info =
        send(&setup.app, graphql(format!(r#"{{ authRequest(id: "{auth_request}") {{ application scopes }} }}"#), None))
            .await;
    assert_eq!(info.body["data"]["authRequest"], json!({ "application": "App", "scopes": ["openid", "email"] }));
    let finished = send(
        &setup.app,
        graphql(format!(r#"mutation {{ finishAuthRequest(id: "{auth_request}") }}"#), Some(token.clone())),
    )
    .await;
    assert!(finished.body["data"]["finishAuthRequest"].as_str().unwrap().starts_with(CALLBACK));
    let again =
        send(&setup.app, graphql(format!(r#"mutation {{ finishAuthRequest(id: "{auth_request}") }}"#), Some(token)))
            .await;
    assert_eq!(again.body["errors"][0]["extensions"]["code"], "NOT_FOUND");
}

fn form_post(path: &str, setup: &Setup, pairs: &[(&str, &str)]) -> Request<Body> {
    let form = kernoid_codec::percent::form::encode(pairs.iter().copied());
    Request::post(path)
        .header("host", HOST)
        .header("content-type", "application/x-www-form-urlencoded")
        .header(
            header::AUTHORIZATION,
            format!("Basic {}", STANDARD.encode(format!("{}:{}", setup.client_id, setup.secret))),
        )
        .body(Body::from(form))
        .unwrap()
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn refresh_revoke_and_logout_over_http(pool: PgPool) {
    let setup = setup(&pool).await;
    let configuration = send(&setup.app, get("/.well-known/openid-configuration").body(Body::empty()).unwrap()).await;
    assert_eq!(configuration.body["end_session_endpoint"], "https://login.firma.de/oidc/v1/end_session");
    assert_eq!(
        configuration.body["grant_types_supported"],
        json!([
            "authorization_code",
            "refresh_token",
            "urn:ietf:params:oauth:grant-type:device_code",
            "client_credentials"
        ])
    );
    assert_eq!(
        configuration.body["device_authorization_endpoint"],
        "https://login.firma.de/oauth/v2/device_authorization"
    );

    // A device's login (RFC 8628) over HTTP: the codes, then the device polls too early.
    let device = send(&setup.app, form_post("/oauth/v2/device_authorization", &setup, &[("scope", "openid")])).await;
    assert_eq!(device.status, StatusCode::OK);
    assert_eq!(device.body["verification_uri"], "https://login.firma.de/login/device");
    assert_eq!(device.body["interval"], 5);
    let device_code = device.body["device_code"].as_str().unwrap();
    let grant = "urn:ietf:params:oauth:grant-type:device_code";
    let poll = [("grant_type", grant), ("device_code", device_code)];
    let pending = send(&setup.app, form_post("/oauth/v2/token", &setup, &poll)).await;
    assert_eq!((pending.status, &pending.body["error"]), (StatusCode::BAD_REQUEST, &json!("authorization_pending")));
    let slower = send(&setup.app, form_post("/oauth/v2/token", &setup, &poll)).await;
    assert_eq!(slower.body["error"], "slow_down");

    let code = code(&setup).await;
    let tokens = send(&setup.app, token_request(&setup, &code, &setup.secret)).await.body;
    let refresh = tokens["refresh_token"].as_str().unwrap();
    let refreshed = send(
        &setup.app,
        form_post("/oauth/v2/token", &setup, &[("grant_type", "refresh_token"), ("refresh_token", refresh)]),
    )
    .await;
    assert_eq!(refreshed.status, StatusCode::OK);
    let next = refreshed.body["refresh_token"].as_str().unwrap().to_owned();
    let wider = send(
        &setup.app,
        form_post(
            "/oauth/v2/token",
            &setup,
            &[("grant_type", "refresh_token"), ("refresh_token", &next), ("scope", "openid profile")],
        ),
    )
    .await;
    assert_eq!(wider.body["error"], "invalid_scope");

    // Revocation answers 200 also for tokens it does not know.
    let revoked = send(&setup.app, form_post("/oauth/v2/revoke", &setup, &[("token", "krt1.unknown")])).await;
    assert_eq!(revoked.status, StatusCode::OK);

    // Logout with the ID token: back to the registered URI, the session and its tokens end.
    let id_token = refreshed.body["id_token"].as_str().unwrap();
    let query = kernoid_codec::percent::form::encode([
        ("id_token_hint", id_token),
        ("post_logout_redirect_uri", LOGGED_OUT),
        ("state", "s1"),
    ]);
    let out = send(&setup.app, get(&format!("/oidc/v1/end_session?{query}")).body(Body::empty()).unwrap()).await;
    assert_eq!(out.status, StatusCode::SEE_OTHER);
    assert_eq!(out.headers[header::LOCATION], "https://app.firma.de/bye?state=s1");
    let after = send(
        &setup.app,
        form_post("/oauth/v2/token", &setup, &[("grant_type", "refresh_token"), ("refresh_token", &next)]),
    )
    .await;
    assert_eq!(after.body["error"], "invalid_grant");

    // Without one, a browser gets a page to read, a program what it can parse.
    let hint = kernoid_codec::percent::form::encode([("id_token_hint", id_token)]);
    let path = format!("/oidc/v1/end_session?{hint}");
    let page = get(&path).header(header::ACCEPT, "text/html,application/xhtml+xml,*/*;q=0.8");
    let page = send(&setup.app, page.body(Body::empty()).unwrap()).await;
    assert_eq!(
        (page.status, &page.headers[header::LOCATION]),
        (StatusCode::SEE_OTHER, &"/login/logged-out".parse().unwrap())
    );
    let program = send(&setup.app, get(&path).body(Body::empty()).unwrap()).await;
    assert_eq!((program.status, program.body), (StatusCode::OK, json!({ "logged_out": true })));

    // Without an ID token nobody's session ends, and nobody is told so.
    let bare = "/oidc/v1/end_session";
    let program = send(&setup.app, get(bare).body(Body::empty()).unwrap()).await;
    assert_eq!((program.status, program.body), (StatusCode::OK, json!({ "logged_out": false })));
    let login = Request::post("/v1/sessions").header("host", HOST).header("content-type", "application/json");
    let login = login.body(Body::from(json!({ "address": "alice@firma.de", "password": PASSWORD }).to_string()));
    let session = send(&setup.app, login.unwrap()).await.body["token"].as_str().unwrap().to_owned();
    let query = kernoid_codec::percent::form::encode([
        ("client_id", setup.client_id.as_str()),
        ("post_logout_redirect_uri", LOGGED_OUT),
        ("state", "s 2"),
    ]);
    let browser = async |request: axum::http::request::Builder, body: String| {
        let request = request
            .header(header::ACCEPT, "text/html")
            .header(header::COOKIE, format!("__Host-kernoid-session={session}"))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        let answer = send(&setup.app, request.body(Body::from(body)).unwrap()).await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER);
        answer.headers[header::LOCATION].to_str().unwrap().to_owned()
    };
    // Still logged in: the person is asked. The token of the session that ended above changes nothing about it, and is
    // not handed on.
    assert_eq!(browser(get(bare), String::new()).await, "/login/logout");
    assert_eq!(browser(get(&format!("{bare}?{query}")), String::new()).await, format!("/login/logout?{query}"));
    let old = format!("{bare}?{query}&{hint}");
    assert_eq!(browser(get(&old), String::new()).await, format!("/login/logout?{query}"));
    // Another site's form comes without the cookie: a GET shows who is logged in.
    let form = Request::post(bare).header("host", HOST);
    assert_eq!(browser(form, format!("{query}&{hint}")).await, format!("{bare}?{query}"));
    // Logged out: on to the application.
    let logout = Request::post("/v1/sessions/current/logout")
        .header("host", HOST)
        .header(header::AUTHORIZATION, format!("Bearer {session}"));
    assert!(send(&setup.app, logout.body(Body::empty()).unwrap()).await.status.is_success());
    assert_eq!(browser(get(&format!("{bare}?{query}")), String::new()).await, "https://app.firma.de/bye?state=s+2");
    assert_eq!(browser(get(bare), String::new()).await, "/login/logged-out");

    // An unregistered redirect is not followed.
    let evil = kernoid_codec::percent::form::encode([
        ("client_id", setup.client_id.as_str()),
        ("post_logout_redirect_uri", "https://evil.example/"),
    ]);
    let refused = send(&setup.app, get(&format!("/oidc/v1/end_session?{evil}")).body(Body::empty()).unwrap()).await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    assert!(refused.headers.get(header::LOCATION).is_none());
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn the_login_ui_sees_prompt_and_can_decline(pool: PgPool) {
    let setup = setup(&pool).await;
    let path = format!("{}&prompt=none", authorize_path(&setup.client_id, CALLBACK));
    let started = send(&setup.app, get(&path).body(Body::empty()).unwrap()).await;
    let auth_request = query(started.headers[header::LOCATION].to_str().unwrap())["authRequest"].clone();
    let info = send(&setup.app, get(&format!("/v1/auth-requests/{auth_request}")).body(Body::empty()).unwrap()).await;
    assert_eq!(info.body["prompt"], json!(["none"]));

    let declined = send(
        &setup.app,
        Request::post(format!("/v1/auth-requests/{auth_request}/decline"))
            .header("host", HOST)
            .header("content-type", "application/json")
            .body(Body::from(json!({ "error": "login_required" }).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(declined.status, StatusCode::OK);
    let params = query(declined.body["callback_url"].as_str().unwrap());
    assert_eq!((params["error"].as_str(), params["state"].as_str()), ("login_required", "af0ifjsldkj"));
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn a_required_second_factor_is_a_problem_the_login_ui_recognises(pool: PgPool) {
    let setup = setup(&pool).await;
    let oidc = Oidc::new(EventStore::new(pool.clone()), MainKeys::new(Key::random().unwrap(), Vec::new()), "https");
    oidc.update_application(
        setup.client_id.parse().unwrap(),
        &ApplicationUpdate { mfa_required: Some(true), ..Default::default() },
        "test",
    )
    .await
    .unwrap();

    let started = send(&setup.app, get(&authorize_path(&setup.client_id, CALLBACK)).body(Body::empty()).unwrap()).await;
    let auth_request = query(started.headers[header::LOCATION].to_str().unwrap())["authRequest"].clone();
    let session = send(
        &setup.app,
        Request::post("/v1/sessions")
            .header("host", HOST)
            .header("content-type", "application/json")
            .body(Body::from(json!({ "address": "alice@firma.de", "password": PASSWORD }).to_string()))
            .unwrap(),
    )
    .await;
    let token = session.body["token"].as_str().unwrap();
    let finish = || {
        Request::post(format!("/v1/auth-requests/{auth_request}"))
            .header("host", HOST)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap()
    };
    let refused = send(&setup.app, finish()).await;
    assert_eq!(
        (refused.status, refused.body["type"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("urn:kernoid:problem:mfa-required"))
    );

    // The UI asks for a recovery code (the account has no other factor yet), then finishes.
    let codes = send(
        &setup.app,
        Request::post("/v1/account/recovery-codes")
            .header("host", HOST)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(codes.headers[header::CACHE_CONTROL], "no-store");
    let code = codes.body["codes"][0].as_str().unwrap();
    let checked = send(
        &setup.app,
        Request::post("/v1/sessions/current/recovery")
            .header("host", HOST)
            .header("content-type", "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::from(json!({ "code": code }).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(checked.body["checks"], json!(["password", "recovery"]));
    assert_eq!(send(&setup.app, finish()).await.status, StatusCode::OK);
}

/// Authorize and log in as the login UI does; returns the auth request and the session token.
async fn started_login(setup: &Setup, scope: &str) -> (String, String) {
    let path = authorize_path(&setup.client_id, CALLBACK).replace("scope=openid+email", &format!("scope={scope}"));
    let started = send(&setup.app, get(&path).body(Body::empty()).unwrap()).await;
    let auth_request = query(started.headers[header::LOCATION].to_str().unwrap())["authRequest"].clone();
    let session = send(
        &setup.app,
        Request::post("/v1/sessions")
            .header("host", HOST)
            .header("content-type", "application/json")
            .body(Body::from(json!({ "address": "alice@firma.de", "password": PASSWORD }).to_string()))
            .unwrap(),
    )
    .await;
    (auth_request, session.body["token"].as_str().unwrap().to_owned())
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn consent_introspection_and_frontchannel_logout_over_http(pool: PgPool) {
    let setup = setup(&pool).await;
    let oidc = Oidc::new(EventStore::new(pool.clone()), MainKeys::new(Key::random().unwrap(), Vec::new()), "https");
    let options = kernoid_passport::application::AppOptions {
        offline_access: true,
        frontchannel_logout_uri: Some("https://app.firma.de/fc-logout".into()),
        ..Default::default()
    };
    oidc.update_application(
        setup.client_id.parse().unwrap(),
        &ApplicationUpdate { options: Some(options), ..Default::default() },
        "test",
    )
    .await
    .unwrap();
    let configuration = send(&setup.app, get("/.well-known/openid-configuration").body(Body::empty()).unwrap()).await;
    assert_eq!(configuration.body["introspection_endpoint"], "https://login.firma.de/oauth/v2/introspect");
    assert_eq!(configuration.body["backchannel_logout_supported"], true);

    let (auth_request, token) = started_login(&setup, "openid+offline_access").await;
    let finish = |body: Option<Value>| {
        let request = Request::post(format!("/v1/auth-requests/{auth_request}"))
            .header("host", HOST)
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        match body {
            Some(body) => request.header("content-type", "application/json").body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        }
        .unwrap()
    };
    let refused = send(&setup.app, finish(None)).await;
    assert_eq!(
        (refused.status, refused.body["type"].as_str()),
        (StatusCode::FORBIDDEN, Some("urn:kernoid:problem:consent-required"))
    );
    let finished = send(&setup.app, finish(Some(json!({ "consent": true })))).await;
    assert_eq!(finished.status, StatusCode::OK);
    let code = query(finished.body["callback_url"].as_str().unwrap())["code"].clone();
    let tokens = send(&setup.app, token_request(&setup, &code, &setup.secret)).await.body;
    assert_eq!(tokens["scope"], "openid offline_access");

    // The account sees its consent.
    let bearer = |request: axum::http::request::Builder| {
        request.header(header::AUTHORIZATION, format!("Bearer {token}")).body(Body::empty()).unwrap()
    };
    let consents = send(&setup.app, bearer(get("/v1/account/consents"))).await;
    assert_eq!(consents.body[0]["application"], setup.client_id.as_str());
    assert_eq!(consents.body[0]["scopes"], json!(["openid", "offline_access"]));

    // Introspection by the application itself (a confidential client).
    let access = tokens["access_token"].as_str().unwrap();
    let answer = send(&setup.app, form_post("/oauth/v2/introspect", &setup, &[("token", access)])).await;
    assert_eq!((answer.status, &answer.body["active"]), (StatusCode::OK, &json!(true)));
    assert_eq!(answer.headers[header::CACHE_CONTROL], "no-store");

    // Logout: a page with a frame for the application's front-channel URI, then on to the redirect.
    let query = kernoid_codec::percent::form::encode([
        ("id_token_hint", tokens["id_token"].as_str().unwrap()),
        ("post_logout_redirect_uri", LOGGED_OUT),
    ]);
    let response = setup
        .app
        .clone()
        .oneshot(
            get(&format!("/oidc/v1/end_session?{query}"))
                .header(header::ACCEPT_LANGUAGE, "de-DE,de;q=0.9,en;q=0.8")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let policy = response.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().to_owned();
    assert_eq!(policy, "default-src 'none'; frame-src https://app.firma.de; frame-ancestors 'none'");
    let page = String::from_utf8(response.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(page.contains("<iframe src=\"https://app.firma.de/fc-logout?iss=https%3A%2F%2Flogin.firma.de&amp;sid="));
    assert!(page.contains("content=\"2;url=https://app.firma.de/bye\""), "{page}");
    assert!(page.contains("Sie sind abgemeldet."), "{page}");

    // Offline access outlives the logout, until the account withdraws its consent.
    let refresh = tokens["refresh_token"].as_str().unwrap();
    let refreshed = send(
        &setup.app,
        form_post("/oauth/v2/token", &setup, &[("grant_type", "refresh_token"), ("refresh_token", refresh)]),
    )
    .await;
    assert_eq!(refreshed.status, StatusCode::OK);
    let (auth_request, token) = started_login(&setup, "openid").await;
    let _ = auth_request;
    let withdrawn = send(
        &setup.app,
        Request::delete(format!("/v1/account/consents/{}", setup.client_id))
            .header("host", HOST)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(withdrawn.status, StatusCode::NO_CONTENT);
    let next = refreshed.body["refresh_token"].as_str().unwrap();
    let after = send(
        &setup.app,
        form_post("/oauth/v2/token", &setup, &[("grant_type", "refresh_token"), ("refresh_token", next)]),
    )
    .await;
    assert_eq!(after.body["error"], "invalid_grant");
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn the_instances_own_login_ui_may_call_the_api(pool: PgPool) {
    let setup = setup(&pool).await;
    let identity = Identity::new(EventStore::new(pool.clone()));
    let instance = identity.instance_by_host(HOST).await.unwrap().unwrap();
    let preflight = |origin: &str| {
        Request::options("/v1/sessions")
            .header("host", HOST)
            .header(header::ORIGIN, origin)
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
            .body(Body::empty())
            .unwrap()
    };
    // Without a login UI of its own, no origin may.
    let answer = send(&setup.app, preflight("https://anmeldung.firma.de")).await;
    assert!(answer.headers.get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none());

    identity.set_login_ui(instance.id, Some("https://anmeldung.firma.de/login"), "test").await.unwrap();
    let answer = send(&setup.app, preflight("https://anmeldung.firma.de")).await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);
    assert_eq!(answer.headers[header::ACCESS_CONTROL_ALLOW_ORIGIN], "https://anmeldung.firma.de");
    assert!(answer.headers[header::ACCESS_CONTROL_ALLOW_HEADERS].to_str().unwrap().contains("authorization"));
    // With the session cookie, on the same site – and the CSRF header.
    assert_eq!(answer.headers[header::ACCESS_CONTROL_ALLOW_CREDENTIALS], "true");
    assert!(answer.headers[header::ACCESS_CONTROL_ALLOW_HEADERS].to_str().unwrap().contains("kernoid-csrf"));
    let other = send(&setup.app, preflight("https://evil.example")).await;
    assert!(other.headers.get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none());

    // The real request carries the header, too; authorize sends the browser to the login UI.
    let session = send(
        &setup.app,
        Request::post("/v1/sessions")
            .header("host", HOST)
            .header(header::ORIGIN, "https://anmeldung.firma.de")
            .header("content-type", "application/json")
            .body(Body::from(json!({ "address": "alice@firma.de", "password": PASSWORD }).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(session.status, StatusCode::CREATED);
    assert_eq!(session.headers[header::ACCESS_CONTROL_ALLOW_ORIGIN], "https://anmeldung.firma.de");
    let started = send(&setup.app, get(&authorize_path(&setup.client_id, CALLBACK)).body(Body::empty()).unwrap()).await;
    let location = started.headers[header::LOCATION].to_str().unwrap();
    assert!(location.starts_with("https://anmeldung.firma.de/login?authRequest="), "{location}");
}

/// Authorizes `client` for `redirect` as whoever opens the address in the person's browser; returns the auth request.
async fn asked(setup: &Setup, client: &str, redirect: &str, more: &str) -> String {
    let path = format!("{}{more}", authorize_path(client, redirect));
    let started = send(&setup.app, get(&path).body(Body::empty()).unwrap()).await;
    assert_eq!(started.status, StatusCode::SEE_OTHER, "{redirect}: {}", started.body);
    query(started.headers[header::LOCATION].to_str().unwrap())["authRequest"].clone()
}

/// What the login UI of the instance sends to finish an auth request, with the browser's session cookie.
fn finish_in_browser(auth_request: &str, cookie: &str, body: &Value) -> Request<Body> {
    Request::post(format!("/v1/auth-requests/{auth_request}"))
        .header("host", HOST)
        .header("origin", format!("https://{HOST}"))
        .header("kernoid-csrf", "1")
        .header("content-type", "application/json")
        .header(header::COOKIE, cookie)
        .body(Body::from(body.to_string()))
        .unwrap()
}

/// Logs Alice in as a browser; returns its cookie.
async fn browser_session(setup: &Setup) -> String {
    let login = json!({ "address": "alice@firma.de", "password": PASSWORD, "cookie": true }).to_string();
    let request = Request::post("/v1/sessions").header("host", HOST).header("content-type", "application/json");
    let session = send(&setup.app, request.body(Body::from(login)).unwrap()).await;
    assert_eq!(session.status, StatusCode::CREATED, "{}", session.body);
    session.headers[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_owned()
}

/// RFC 8252, 8.6: nobody can tell which program on a device started a login that is answered to a private scheme or a
/// loopback address, so a session in the browser alone does not finish it.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn an_answer_to_a_program_on_the_device_needs_the_persons_confirmation(pool: PgPool) {
    let setup = setup(&pool).await;
    let cookie = browser_session(&setup).await;
    let discovery = send(&setup.app, get("/.well-known/openid-configuration").body(Body::empty()).unwrap()).await.body;
    let apps = discovery["kernoid_apps_client_id"].as_str().unwrap();

    for redirect in ["dev.kernoid.kernoid:/oauth", "http://127.0.0.1:53817/oauth", "http://[::1]:53817/oauth"] {
        let request = asked(&setup, apps, redirect, "").await;
        for body in [json!({}), json!({ "confirmed": false }), json!({ "consent": true })] {
            let refused = send(&setup.app, finish_in_browser(&request, &cookie, &body)).await;
            assert_eq!(
                (refused.status, refused.body["type"].as_str()),
                (StatusCode::FORBIDDEN, Some("urn:kernoid:problem:confirmation-required")),
                "{redirect} {body}"
            );
        }
        let info = send(&setup.app, get(&format!("/v1/auth-requests/{request}")).body(Body::empty()).unwrap()).await;
        assert_eq!(info.body["confirmation"], json!(true), "{redirect}");
        // Another request waits meanwhile: confirming this one says nothing about it, and works once.
        let other = asked(&setup, apps, redirect, "").await;
        let confirmed = json!({ "confirmed": true });
        let finished = send(&setup.app, finish_in_browser(&request, &cookie, &confirmed)).await;
        assert_eq!(finished.status, StatusCode::OK, "{redirect}: {}", finished.body);
        assert!(finished.body["callback_url"].as_str().unwrap().starts_with(redirect));
        let again = send(&setup.app, finish_in_browser(&request, &cookie, &confirmed)).await;
        assert_eq!(again.status, StatusCode::NOT_FOUND, "{redirect}");
        let unconfirmed = send(&setup.app, finish_in_browser(&other, &cookie, &json!({}))).await;
        assert_eq!(unconfirmed.status, StatusCode::FORBIDDEN, "{redirect}");
    }

    // With prompt=none nobody was asked, whatever the page says; it tells the application so.
    let silent = asked(&setup, apps, "http://127.0.0.1:53817/oauth", "&prompt=none").await;
    let refused = send(&setup.app, finish_in_browser(&silent, &cookie, &json!({ "confirmed": true }))).await;
    assert_eq!(refused.body["type"], "urn:kernoid:problem:confirmation-required");

    // GraphQL asks the same.
    let token = cookie.split_once('=').unwrap().1;
    let graphql = |arguments: &str| {
        let query = format!("mutation {{ finishAuthRequest({arguments}) }}");
        Request::post("/graphql")
            .header("host", HOST)
            .header("content-type", "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::from(json!({ "query": query }).to_string()))
            .unwrap()
    };
    let request = asked(&setup, apps, "dev.kernoid.kernoid:/oauth", "").await;
    let refused = send(&setup.app, graphql(&format!(r#"id: "{request}", consent: true"#))).await;
    assert_eq!(refused.body["errors"][0]["extensions"]["code"], "CONFIRMATION_REQUIRED", "{}", refused.body);
    let finished = send(&setup.app, graphql(&format!(r#"id: "{request}", confirmed: true"#))).await;
    assert!(finished.body["data"]["finishAuthRequest"].is_string(), "{}", finished.body);

    // A web application's answer goes to its own site: nothing changes.
    let web = asked(&setup, &setup.client_id, CALLBACK, "").await;
    let info = send(&setup.app, get(&format!("/v1/auth-requests/{web}")).body(Body::empty()).unwrap()).await;
    assert_eq!(info.body["confirmation"], json!(false));
    assert_eq!(send(&setup.app, finish_in_browser(&web, &cookie, &json!({}))).await.status, StatusCode::OK);
}

/// Another site can neither send the confirmation with the person's cookie nor have it sent by a form.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn another_site_cannot_confirm_a_login(pool: PgPool) {
    let setup = setup(&pool).await;
    let cookie = browser_session(&setup).await;
    let discovery = send(&setup.app, get("/.well-known/openid-configuration").body(Body::empty()).unwrap()).await.body;
    let apps = discovery["kernoid_apps_client_id"].as_str().unwrap();
    let request = asked(&setup, apps, "http://127.0.0.1:53817/oauth", "").await;
    let path = format!("/v1/auth-requests/{request}");
    let post = |kind: &str, origin: Option<&str>, marked: bool, body: &str| {
        let mut post = Request::post(&path).header("host", HOST).header(header::COOKIE, &cookie);
        post = post.header("content-type", kind);
        if let Some(origin) = origin {
            post = post.header("origin", origin);
        }
        if marked {
            post = post.header("kernoid-csrf", "1");
        }
        post.body(Body::from(body.to_owned())).unwrap()
    };
    let (own, json) = (format!("https://{HOST}"), r#"{"confirmed":true}"#);
    for (kind, origin, marked, body) in [
        ("application/x-www-form-urlencoded", Some("https://evil.example"), false, "confirmed=true"),
        ("text/plain", Some("https://evil.example"), false, json),
        ("text/plain", Some("null"), false, json),
        ("application/json", Some("https://evil.example"), true, json),
        ("application/json", Some("http://127.0.0.1:53817"), true, json),
        ("application/json", None, true, json),
        ("application/json", Some(own.as_str()), false, json),
    ] {
        let refused = send(&setup.app, post(kind, origin, marked, body)).await;
        assert_eq!(
            (refused.status, refused.body["type"].as_str()),
            (StatusCode::FORBIDDEN, Some("urn:kernoid:problem:csrf")),
            "{kind} {origin:?} {marked}"
        );
    }
    // Nor may a page of another origin ask for it at all.
    let preflight = Request::options(&path)
        .header("host", HOST)
        .header("origin", "https://evil.example")
        .header("access-control-request-method", "POST")
        .header("access-control-request-headers", "kernoid-csrf,content-type")
        .body(Body::empty())
        .unwrap();
    let preflight = send(&setup.app, preflight).await;
    assert!(!preflight.headers.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
    // The request still waits for the person.
    assert_eq!(send(&setup.app, post("application/json", Some(&own), true, json)).await.status, StatusCode::OK);
}

/// Logins of apps, as their person and an administrator see them: kernoid's own app and a registered one, which keep
/// their refresh tokens.
struct Apps {
    setup: Setup,
    identity: Identity,
    alice: uuid::Uuid,
    /// Alice's browser.
    cookie: String,
    /// The administrator's.
    admin: String,
    own: String,
}

/// The tokens an app keeps.
struct Kept {
    client: String,
    secret: Option<String>,
    access: String,
    refresh: String,
}

const OWN_APP: &str = "http://127.0.0.1:53817/oauth";

impl Apps {
    async fn new(pool: &PgPool) -> Self {
        let setup = setup(pool).await;
        let events = EventStore::new(pool.clone());
        let identity = Identity::new(events.clone());
        let alice = identity.account_by_address(&Address::parse("alice@firma.de").unwrap()).await.unwrap().unwrap();
        let bob = identity.add_account(alice.tenant, &Address::parse("bob@firma.de").unwrap(), "Bob", "test").await;
        let bob = bob.unwrap();
        identity.set_password(bob, PASSWORD, "test").await.unwrap();
        let role = kernoid_accounts::role::Role::parse("tenant_admin").unwrap();
        let principal = kernoid_accounts::role::Principal::Account(bob);
        identity.grant_role(alice.tenant, principal, &role, "test").await.unwrap();
        let oidc = Oidc::new(events, MainKeys::new(Key::random().unwrap(), Vec::new()), "https");
        let options = kernoid_passport::application::AppOptions { offline_access: true, ..Default::default() };
        let change = ApplicationUpdate { options: Some(options), ..ApplicationUpdate::default() };
        oidc.update_application(setup.client_id.parse().unwrap(), &change, "test").await.unwrap();
        let discovery = send(&setup.app, get("/.well-known/openid-configuration").body(Body::empty()).unwrap()).await;
        let own = discovery.body["kernoid_apps_client_id"].as_str().unwrap().to_owned();
        let cookie = browser_as(&setup, "alice@firma.de").await;
        let admin = browser_as(&setup, "bob@firma.de").await;
        Self { setup, identity, alice: alice.id, cookie, admin, own }
    }

    async fn call(&self, cookie: &str, method: &str, path: &str, body: Value) -> Answer {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", HOST)
            .header("origin", format!("https://{HOST}"))
            .header("kernoid-csrf", "1")
            .header("content-type", "application/json")
            .header(header::COOKIE, cookie);
        let body = if body.is_null() { Body::empty() } else { Body::from(body.to_string()) };
        send(&self.setup.app, request.body(body).unwrap()).await
    }

    async fn tokens(&self, client: &str, secret: Option<&str>, form: &[(&str, &str)]) -> Answer {
        let mut form = form.to_vec();
        form.push(("client_id", client));
        form.extend(secret.map(|secret| ("client_secret", secret)));
        let request = Request::post("/oauth/v2/token")
            .header("host", HOST)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from(kernoid_codec::percent::form::encode(form)))
            .unwrap();
        send(&self.setup.app, request).await
    }

    /// Alice logs in to an application for good.
    async fn log_in(&self, registered: bool) -> Kept {
        let (client, secret, redirect) = if registered {
            (self.setup.client_id.clone(), Some(self.setup.secret.clone()), CALLBACK)
        } else {
            (self.own.clone(), None, OWN_APP)
        };
        let path = authorize_path(&client, redirect)
            .replace("openid+email", "openid+email+offline_access+urn%3Akernoid%3Adata");
        let started = send(&self.setup.app, get(&path).body(Body::empty()).unwrap()).await;
        let request = query(started.headers[header::LOCATION].to_str().unwrap())["authRequest"].clone();
        let answer = json!({ "confirmed": true, "consent": registered });
        let finished = send(&self.setup.app, finish_in_browser(&request, &self.cookie, &answer)).await;
        let code = query(finished.body["callback_url"].as_str().unwrap())["code"].clone();
        let form = [
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", redirect),
            ("code_verifier", VERIFIER),
        ];
        let tokens = self.tokens(&client, secret.as_deref(), &form).await;
        assert_eq!(tokens.status, StatusCode::OK, "{}", tokens.body);
        let token = |name: &str| tokens.body[name].as_str().unwrap().to_owned();
        Kept { client, secret, access: token("access_token"), refresh: token("refresh_token") }
    }

    /// Whether the app still gets in: with its access token, and with its refresh token – which it renews.
    async fn alive(&self, kept: &mut Kept) -> bool {
        let userinfo = get("/oidc/v1/userinfo").header(header::AUTHORIZATION, format!("Bearer {}", kept.access));
        let access = send(&self.setup.app, userinfo.body(Body::empty()).unwrap()).await.status;
        let form = [("grant_type", "refresh_token"), ("refresh_token", kept.refresh.as_str())];
        let renewed = self.tokens(&kept.client, kept.secret.as_deref(), &form).await;
        if renewed.status == StatusCode::OK {
            assert_eq!(access, StatusCode::OK, "renewed, but its access token was gone");
            kept.access = renewed.body["access_token"].as_str().unwrap().to_owned();
            kept.refresh = renewed.body["refresh_token"].as_str().unwrap().to_owned();
            return true;
        }
        assert_eq!(renewed.body["error"], "invalid_grant");
        assert_eq!(access, StatusCode::UNAUTHORIZED, "the access token outlived the login");
        false
    }

    async fn own_logins(&self) -> Vec<Value> {
        let list = self.call(&self.cookie, "GET", "/v1/account/app-logins", Value::Null).await;
        assert_eq!(list.status, StatusCode::OK, "{}", list.body);
        list.body.as_array().unwrap().clone()
    }
}

async fn browser_as(setup: &Setup, address: &str) -> String {
    let login = json!({ "address": address, "password": PASSWORD, "cookie": true }).to_string();
    let request = Request::post("/v1/sessions")
        .header("host", HOST)
        .header("content-type", "application/json")
        .header("user-agent", "Mozilla/5.0 (Laptop)");
    let session = send(&setup.app, request.body(Body::from(login)).unwrap()).await;
    assert_eq!(session.status, StatusCode::CREATED, "{}", session.body);
    session.headers[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_owned()
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn a_person_sees_and_ends_the_logins_of_their_apps(pool: PgPool) {
    let apps = Apps::new(&pool).await;
    let (mut phone, mut laptop, mut todo) =
        (apps.log_in(false).await, apps.log_in(false).await, apps.log_in(true).await);

    let logins = apps.own_logins().await;
    let names: Vec<_> = logins.iter().map(|login| login["application_name"].as_str().unwrap()).collect();
    assert_eq!(names, ["App", "kernoid", "kernoid"], "newest first");
    let newest = &logins[0];
    assert_eq!(newest["application"], apps.setup.client_id);
    assert_eq!(newest["user_agent"], "Mozilla/5.0 (Laptop)");
    assert_eq!(newest["scopes"], json!(["openid", "email", "offline_access", "urn:kernoid:data"]));
    assert!(newest["created_at"].is_string() && newest["last_used_at"].is_string(), "{newest}");
    // Nothing in it is of use to log in, and its id is not that of the auth request.
    assert!(!newest.to_string().contains("ar1."), "{newest}");
    // Renewing its tokens is the same login, used just now.
    assert!(apps.alive(&mut phone).await);
    let renewed = apps.own_logins().await;
    assert_eq!(renewed[2]["id"], logins[2]["id"]);
    assert_ne!(renewed[2]["last_used_at"], logins[2]["last_used_at"]);

    // One ends, at once and for good; the others stay.
    let path = |login: &Value| format!("/v1/account/app-logins/{}", login["id"].as_str().unwrap());
    // Not by another account.
    let foreign = apps.call(&apps.admin, "DELETE", &path(&logins[2]), Value::Null).await;
    assert_eq!(foreign.status, StatusCode::NOT_FOUND);
    let ended = apps.call(&apps.cookie, "DELETE", &path(&logins[2]), Value::Null).await;
    assert_eq!(ended.status, StatusCode::NO_CONTENT, "{}", ended.body);
    assert!(!apps.alive(&mut phone).await);
    assert!(apps.alive(&mut laptop).await && apps.alive(&mut todo).await);
    let again = apps.call(&apps.cookie, "DELETE", &path(&logins[2]), Value::Null).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);

    // Then all of them, but not the browser's session.
    let ended = apps.call(&apps.cookie, "DELETE", "/v1/account/app-logins", Value::Null).await;
    assert_eq!(ended.status, StatusCode::NO_CONTENT, "{}", ended.body);
    assert!(!apps.alive(&mut laptop).await && !apps.alive(&mut todo).await);
    assert!(apps.own_logins().await.is_empty());

    // The audit log says who ended what.
    let log = sqlx::query!(
        "SELECT creator, payload FROM events WHERE event_type = 'account.app_logins_ended' ORDER BY position",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let by = format!("account:{}", apps.alice);
    assert_eq!(log.len(), 3, "{log:?}");
    assert!(log.iter().all(|event| event.creator == by && event.payload["count"] == 1), "{log:?}");
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn an_administrator_sees_and_ends_the_logins_of_an_accounts_apps(pool: PgPool) {
    let apps = Apps::new(&pool).await;
    let (mut phone, mut todo) = (apps.log_in(false).await, apps.log_in(true).await);
    let path = format!("/v1/accounts/{}/app-logins", apps.alice);
    let list = apps.call(&apps.admin, "GET", &path, Value::Null).await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    let logins = list.body["items"].as_array().unwrap().clone();
    assert_eq!(logins.len(), 2);
    // Alice administers nobody.
    assert_eq!(apps.call(&apps.cookie, "GET", &path, Value::Null).await.status, StatusCode::FORBIDDEN);
    assert_eq!(apps.call(&apps.cookie, "DELETE", &path, Value::Null).await.status, StatusCode::FORBIDDEN);

    let own = logins.iter().find(|login| login["application_name"] == "kernoid").unwrap();
    let one = format!("{path}/{}", own["id"].as_str().unwrap());
    assert_eq!(apps.call(&apps.admin, "DELETE", &one, Value::Null).await.status, StatusCode::NO_CONTENT);
    assert!(!apps.alive(&mut phone).await && apps.alive(&mut todo).await);
    assert_eq!(apps.call(&apps.admin, "DELETE", &path, Value::Null).await.status, StatusCode::NO_CONTENT);
    assert!(!apps.alive(&mut todo).await);

    // The same over GraphQL.
    let mut phone = apps.log_in(false).await;
    let graphql = async |cookie: &str, query: String| {
        let answer = apps.call(cookie, "POST", "/graphql", json!({ "query": query })).await;
        assert!(answer.body["errors"].is_null(), "{}", answer.body);
        answer.body["data"].clone()
    };
    let mine = graphql(&apps.cookie, "{ myAppLogins { id applicationName scopes } }".into()).await;
    let id = mine["myAppLogins"][0]["id"].as_str().unwrap();
    let query = format!("{{ accountAppLogins(account: \"{}\") {{ items {{ id }} }} }}", apps.alice);
    assert_eq!(graphql(&apps.admin, query).await["accountAppLogins"]["items"][0]["id"], id);
    graphql(&apps.cookie, format!("mutation {{ endMyAppLogin(id: \"{id}\") }}")).await;
    assert!(!apps.alive(&mut phone).await);
    let mut phone = apps.log_in(false).await;
    graphql(&apps.cookie, "mutation { endMyAppLogins }".into()).await;
    assert!(!apps.alive(&mut phone).await);
    let mut phone = apps.log_in(false).await;
    graphql(&apps.admin, format!("mutation {{ endAccountAppLogins(account: \"{}\") }}", apps.alice)).await;
    assert!(!apps.alive(&mut phone).await);
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn a_new_password_ends_the_logins_of_apps(pool: PgPool) {
    let apps = Apps::new(&pool).await;
    const NEW: &str = "another long password";
    let change = async |body: Value| apps.call(&apps.cookie, "PUT", "/v1/account/password", body).await.status;

    // By the person: with it, unless they say otherwise.
    let (mut phone, mut todo) = (apps.log_in(false).await, apps.log_in(true).await);
    let keep = json!({ "current_password": PASSWORD, "new_password": NEW, "keep_app_logins": true });
    assert_eq!(change(keep).await, StatusCode::NO_CONTENT);
    assert!(apps.alive(&mut phone).await && apps.alive(&mut todo).await);
    assert_eq!(change(json!({ "current_password": NEW, "new_password": PASSWORD })).await, StatusCode::NO_CONTENT);
    assert!(!apps.alive(&mut phone).await && !apps.alive(&mut todo).await);
    // The session it was changed in stays.
    assert!(apps.own_logins().await.is_empty());

    // An administrator's new password always does.
    let mut phone = apps.log_in(false).await;
    let path = format!("/v1/accounts/{}/password", apps.alice);
    let set = apps.call(&apps.admin, "PUT", &path, json!({ "password": PASSWORD })).await;
    assert_eq!(set.status, StatusCode::NO_CONTENT, "{}", set.body);
    assert!(!apps.alive(&mut phone).await);
}

/// A code and a device waiting for its tokens are logins, too, though no token is there yet.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn a_new_password_ends_a_login_whose_tokens_are_not_fetched_yet(pool: PgPool) {
    let apps = Apps::new(&pool).await;
    let request = asked(&apps.setup, &apps.own, OWN_APP, "").await;
    let answer = json!({ "confirmed": true });
    let finished = send(&apps.setup.app, finish_in_browser(&request, &apps.cookie, &answer)).await;
    let code = query(finished.body["callback_url"].as_str().unwrap())["code"].clone();

    let form =
        kernoid_codec::percent::form::encode([("client_id", apps.own.as_str()), ("scope", "openid offline_access")]);
    let device = Request::post("/oauth/v2/device_authorization")
        .header("host", HOST)
        .header("content-type", "application/x-www-form-urlencoded")
        .header(header::USER_AGENT, "kernoid-tui")
        .body(Body::from(form))
        .unwrap();
    let device = send(&apps.setup.app, device).await.body;
    let waiting: String =
        sqlx::query_scalar!("SELECT id FROM auth_requests WHERE user_code IS NOT NULL").fetch_one(&pool).await.unwrap();
    let agreed = send(&apps.setup.app, finish_in_browser(&waiting, &apps.cookie, &json!({ "consent": true }))).await;
    assert_eq!(agreed.status, StatusCode::OK, "{}", agreed.body);
    // It is known by what the device calls itself, not by the browser it was agreed to in.
    let agent = sqlx::query_scalar!("SELECT user_agent FROM auth_requests WHERE id = $1", waiting)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(agent.as_deref(), Some("kernoid-tui"));

    let change = json!({ "current_password": PASSWORD, "new_password": "another long password" });
    let changed = apps.call(&apps.cookie, "PUT", "/v1/account/password", change).await;
    assert_eq!(changed.status, StatusCode::NO_CONTENT);

    let form =
        [("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", OWN_APP), ("code_verifier", VERIFIER)];
    let tokens = apps.tokens(&apps.own, None, &form).await;
    assert_eq!((tokens.status, &tokens.body["error"]), (StatusCode::BAD_REQUEST, &json!("invalid_grant")));
    let device_code = device["device_code"].as_str().unwrap();
    let form = [("grant_type", "urn:ietf:params:oauth:grant-type:device_code"), ("device_code", device_code)];
    let tokens = apps.tokens(&apps.own, None, &form).await;
    assert_eq!((tokens.status, &tokens.body["error"]), (StatusCode::BAD_REQUEST, &json!("access_denied")));
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn a_deactivated_accounts_tokens_stay_ended(pool: PgPool) {
    let apps = Apps::new(&pool).await;
    let (mut phone, mut todo) = (apps.log_in(false).await, apps.log_in(true).await);
    let path = format!("/v1/accounts/{}", apps.alice);
    for active in [false, true] {
        let changed = apps.call(&apps.admin, "PATCH", &path, json!({ "active": active })).await;
        assert!(changed.status.is_success(), "{}", changed.body);
    }
    assert!(!apps.alive(&mut phone).await && !apps.alive(&mut todo).await);
    assert_eq!(
        apps.call(&apps.cookie, "GET", "/v1/account/consents", Value::Null).await.status,
        StatusCode::UNAUTHORIZED,
        "nor does the browser's session come back"
    );
    // Whoever lost their devices has the logins on them ended, too.
    let apps = Apps { cookie: browser_as(&apps.setup, "alice@firma.de").await, ..apps };
    let mut phone = apps.log_in(false).await;
    apps.identity.add_app_password(apps.alice, "Thunderbird", "test").await.unwrap();
    apps.identity.reset_second_factors(apps.alice, "test").await.unwrap();
    assert!(!apps.alive(&mut phone).await);
}

/// What `kernoid app end-logins` does: of a tenant or the whole instance, and only of the application named.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn an_operator_ends_the_logins_of_an_application(pool: PgPool) {
    use kernoid_accounts::app_login::{AppLogins, Ended};
    let mut apps = Apps::new(&pool).await;
    let alice = apps.identity.account(apps.alice).await.unwrap();
    let (instance, tenant) = (alice.instance, alice.tenant);
    let identity = apps.identity.clone();
    let other = identity.add_tenant(instance, "Other", "test").await.unwrap();
    let domain = DomainName::parse("other.de").unwrap();
    identity.add_tenant_domain(instance, other, &domain, "test").await.unwrap();
    identity.trust_tenant_domain(instance, other, &domain, "test").await.unwrap();
    let carol = identity.add_account(other, &Address::parse("carol@other.de").unwrap(), "Carol", "test").await.unwrap();
    identity.set_password(carol, PASSWORD, "test").await.unwrap();

    let (mut phone, mut laptop, mut todo) =
        (apps.log_in(false).await, apps.log_in(false).await, apps.log_in(true).await);
    apps.cookie = browser_as(&apps.setup, "carol@other.de").await;
    let mut carols = apps.log_in(false).await;

    let own = apps.own.parse().unwrap();
    let all = AppLogins { instance: Some(instance), application: Some(own), ..AppLogins::default() };
    // Counting ends nothing.
    assert_eq!(identity.find_app_logins(all).await.unwrap().len(), 3);
    let of_tenant = AppLogins { tenant: Some(tenant), ..all };
    assert_eq!(identity.find_app_logins(of_tenant).await.unwrap().len(), 2);
    assert!(apps.alive(&mut phone).await);

    let ended = identity.end_logins_of_application(instance, Some(tenant), own, "operator").await.unwrap();
    assert_eq!(ended, Ended { logins: 2, accounts: 1 });
    assert!(!apps.alive(&mut phone).await && !apps.alive(&mut laptop).await);
    assert!(apps.alive(&mut todo).await && apps.alive(&mut carols).await);

    let ended = identity.end_logins_of_application(instance, None, own, "operator").await.unwrap();
    assert_eq!(ended, Ended { logins: 1, accounts: 1 });
    assert!(!apps.alive(&mut carols).await && apps.alive(&mut todo).await);
    let ended = identity.end_logins_of_application(instance, None, own, "operator").await.unwrap();
    assert_eq!(ended, Ended::default());
    // Each account's tenant finds it in its audit log.
    let owners: Vec<uuid::Uuid> =
        sqlx::query_scalar!("SELECT owner FROM events WHERE event_type = 'account.app_logins_ended' ORDER BY position")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(owners, [tenant, other]);
}

/// A token renewed at the moment its login ends does not outlive it.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn a_login_ends_while_its_tokens_are_renewed(pool: PgPool) {
    let apps = Apps::new(&pool).await;
    for _ in 0..12 {
        let kept = apps.log_in(false).await;
        let form = [("grant_type", "refresh_token"), ("refresh_token", kept.refresh.as_str())];
        let (renewed, ended) =
            tokio::join!(apps.tokens(&apps.own, None, &form), apps.identity.end_app_logins(apps.alice, "test"));
        ended.unwrap();
        assert!(renewed.status == StatusCode::OK || renewed.body["error"] == "invalid_grant", "{}", renewed.body);
        let left: i64 = sqlx::query_scalar!(
            r#"SELECT (SELECT count(*) FROM refresh_tokens) + (SELECT count(*) FROM access_tokens) AS "left!""#
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(left, 0, "renewed: {}", renewed.status);
    }
}

/// After a forgotten password nothing stays logged in: whoever knew the old one may have an app of theirs in the account.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn a_password_set_by_a_link_ends_the_logins_of_apps(pool: PgPool) {
    let apps = Apps::new(&pool).await;
    let (mut phone, mut todo) = (apps.log_in(false).await, apps.log_in(true).await);
    let link = apps.identity.make_password_link(apps.alice, "test").await.unwrap();
    let instance = apps.identity.account(apps.alice).await.unwrap().instance;
    apps.identity.set_password_by_link(instance, link.token.expose(), "another long password", None).await.unwrap();
    assert!(!apps.alive(&mut phone).await && !apps.alive(&mut todo).await);
}

/// The same over GraphQL, for the person and for an administrator.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn graphql_lists_and_ends_the_logins_of_apps(pool: PgPool) {
    let apps = Apps::new(&pool).await;
    let ask = async |cookie: &str, query: String| {
        let answer = apps.call(cookie, "POST", "/graphql", json!({ "query": query })).await.body;
        assert!(answer["errors"].is_null(), "{answer}");
        answer["data"].clone()
    };
    let (mut phone, mut todo) = (apps.log_in(false).await, apps.log_in(true).await);
    let mine = ask(&apps.cookie, "{ myAppLogins { id applicationName } }".into()).await;
    assert_eq!(mine["myAppLogins"][0]["applicationName"], "App");
    let id = mine["myAppLogins"][0]["id"].as_str().unwrap();
    ask(&apps.cookie, format!("mutation {{ endMyAppLogin(id: \"{id}\") }}")).await;
    assert!(!apps.alive(&mut todo).await && apps.alive(&mut phone).await);

    let alice = apps.alice;
    let list = ask(&apps.admin, format!("{{ accountAppLogins(account: \"{alice}\") {{ items {{ id }} }} }}")).await;
    assert_eq!(list["accountAppLogins"]["items"].as_array().unwrap().len(), 1);
    ask(&apps.admin, format!("mutation {{ endAccountAppLogins(account: \"{alice}\") }}")).await;
    assert!(!apps.alive(&mut phone).await);
}

/// An administrator who loses the role while they end somebody's logins ends nothing.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn ending_logins_of_apps_needs_the_role_when_it_takes_effect(pool: PgPool) {
    let apps = Apps::new(&pool).await;
    let mut phone = apps.log_in(false).await;
    // Whoever changes who may do what holds this lock of the instance.
    let mut change = pool.begin().await.unwrap();
    sqlx::query!(
        r#"SELECT 1 AS "locked!" FROM instances, pg_advisory_xact_lock(hashtextextended('authority/' || id::text, 0))"#
    )
    .fetch_one(&mut *change)
    .await
    .unwrap();
    let demote = async {
        for _ in 0..40 {
            let waiting = sqlx::query_scalar!(
                r#"SELECT count(*) AS "count!" FROM pg_stat_activity
                   WHERE datname = current_database() AND wait_event_type = 'Lock'"#
            );
            if waiting.fetch_one(&pool).await.unwrap() > 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        sqlx::query!("DELETE FROM role_assignments").execute(&mut *change).await.unwrap();
        change.commit().await.unwrap();
    };
    let path = format!("/v1/accounts/{}/app-logins", apps.alice);
    let (ended, ()) = tokio::join!(apps.call(&apps.admin, "DELETE", &path, Value::Null), demote);
    assert_eq!(ended.status, StatusCode::FORBIDDEN, "{}", ended.body);
    assert!(apps.alive(&mut phone).await);
}

/// The audit log says so when somebody who changes their password leaves their apps logged in.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn the_audit_log_says_what_a_new_password_kept(pool: PgPool) {
    let apps = Apps::new(&pool).await;
    const NEW: &str = "another long password";
    let keep = json!({ "current_password": PASSWORD, "new_password": NEW, "keep_app_logins": true, "keep_app_passwords": true });
    let end = json!({ "current_password": NEW, "new_password": PASSWORD });
    for body in [keep, end] {
        let changed = apps.call(&apps.cookie, "PUT", "/v1/account/password", body).await;
        assert_eq!(changed.status, StatusCode::NO_CONTENT, "{}", changed.body);
    }
    let path = format!("/v1/audit?aggregate_type=account&aggregate_id={}", apps.alice);
    let log = apps.call(&apps.admin, "GET", &path, Value::Null).await;
    let changes = log.body["items"].as_array().unwrap().iter();
    let mut changes = changes.filter(|entry| entry["event_type"] == "account.password_changed");
    assert_eq!(changes.next().unwrap()["payload"], Value::Null, "nothing kept");
    assert_eq!(changes.next().unwrap()["payload"], json!({ "app_logins": true, "app_passwords": true }));
}

/// Whether a mail program still gets in with an app password.
async fn gets_in(apps: &Apps, secret: &str) -> bool {
    apps.identity.program_login("alice@firma.de", secret, None, &[], None).await.is_ok()
}

/// Whoever knew the old password may have made themselves an app password.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn a_new_password_ends_app_passwords(pool: PgPool) {
    let apps = Apps::new(&pool).await;
    const NEW: &str = "another long password";
    let add = async |name: &str| apps.identity.add_app_password(apps.alice, name, "test").await.unwrap().1;
    let change = async |body: Value| {
        let changed = apps.call(&apps.cookie, "PUT", "/v1/account/password", body).await;
        assert_eq!(changed.status, StatusCode::NO_CONTENT, "{}", changed.body);
    };

    // By the person: with it, unless they say otherwise – apart from what they say of their apps.
    let (mail, phone) = (add("Thunderbird").await, add("Phone").await);
    let mut app = apps.log_in(false).await;
    change(json!({ "current_password": PASSWORD, "new_password": NEW, "keep_app_passwords": true })).await;
    assert!(gets_in(&apps, &mail).await && gets_in(&apps, &phone).await);
    assert!(!apps.alive(&mut app).await);
    let mut app = apps.log_in(false).await;
    change(json!({ "current_password": NEW, "new_password": PASSWORD, "keep_app_logins": true })).await;
    assert!(!gets_in(&apps, &mail).await && !gets_in(&apps, &phone).await);
    assert!(apps.alive(&mut app).await);
    let log = sqlx::query!("SELECT creator FROM events WHERE event_type = 'account.app_password_removed'")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(log.len(), 2);
    assert!(log.iter().all(|event| event.creator == format!("account:{}", apps.alice)), "{log:?}");

    // An administrator's new password always does, however it is set.
    let account = format!("/v1/accounts/{}", apps.alice);
    let mail = add("Thunderbird").await;
    let set = apps.call(&apps.admin, "PUT", &format!("{account}/password"), json!({ "password": PASSWORD })).await;
    assert_eq!(set.status, StatusCode::NO_CONTENT, "{}", set.body);
    assert!(!gets_in(&apps, &mail).await);
    let mail = add("Thunderbird").await;
    let change = kernoid_accounts::account::AccountUpdate { password: Some(NEW.into()), ..Default::default() };
    apps.identity.update_account(apps.alice, &change, "test").await.unwrap();
    assert!(!gets_in(&apps, &mail).await);

    // So does one set after it was forgotten.
    let mail = add("Thunderbird").await;
    let link = apps.identity.make_password_link(apps.alice, "test").await.unwrap();
    let instance = apps.identity.account(apps.alice).await.unwrap().instance;
    apps.identity.set_password_by_link(instance, link.token.expose(), PASSWORD, None).await.unwrap();
    assert!(!gets_in(&apps, &mail).await);
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn an_administrator_sees_and_removes_an_accounts_app_passwords(pool: PgPool) {
    let apps = Apps::new(&pool).await;
    let mut secrets = Vec::new();
    for name in ["Thunderbird", "Phone", "Tablet"] {
        secrets.push(apps.identity.add_app_password(apps.alice, name, "test").await.unwrap().1);
    }
    assert!(gets_in(&apps, &secrets[0]).await);
    let path = format!("/v1/accounts/{}/app-passwords", apps.alice);
    let list = apps.call(&apps.admin, "GET", &path, Value::Null).await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    let entries = list.body["items"].as_array().unwrap().clone();
    let entry = |name: &str| entries.iter().find(|entry| entry["name"] == name).unwrap().clone();
    assert_eq!(entries.len(), 3);
    assert!(entry("Thunderbird")["last_used_at"].is_string() && entry("Thunderbird")["created_at"].is_string());
    assert!(entry("Phone")["last_used_at"].is_null());
    // Never what one logs in with.
    let mut members: Vec<_> = entries[0].as_object().unwrap().keys().cloned().collect();
    members.sort();
    assert_eq!(members, ["created_at", "id", "last_used_at", "name"]);

    // Alice administers nobody.
    let one = |name: &str| format!("{path}/{}", entry(name)["id"].as_str().unwrap());
    for (method, path) in [("GET", &path), ("DELETE", &path), ("DELETE", &one("Phone"))] {
        assert_eq!(apps.call(&apps.cookie, method, path, Value::Null).await.status, StatusCode::FORBIDDEN);
    }
    assert_eq!(apps.call(&apps.admin, "DELETE", &one("Phone"), Value::Null).await.status, StatusCode::NO_CONTENT);
    assert_eq!(apps.call(&apps.admin, "DELETE", &one("Phone"), Value::Null).await.status, StatusCode::NOT_FOUND);
    assert!(gets_in(&apps, &secrets[0]).await && !gets_in(&apps, &secrets[1]).await);
    assert_eq!(apps.call(&apps.admin, "DELETE", &path, Value::Null).await.status, StatusCode::NO_CONTENT);
    assert!(!gets_in(&apps, &secrets[0]).await && !gets_in(&apps, &secrets[2]).await);
    let by_alice = sqlx::query_scalar!(
        "SELECT count(*) FROM events WHERE event_type = 'account.app_password_removed' AND creator LIKE $1",
        format!("%{}%", apps.alice),
    );
    assert_eq!(by_alice.fetch_one(&pool).await.unwrap(), Some(0), "the audit log names the administrator");

    // The same over GraphQL.
    let secret = apps.identity.add_app_password(apps.alice, "Phone", "test").await.unwrap().1;
    let graphql = async |query: String| {
        let answer = apps.call(&apps.admin, "POST", "/graphql", json!({ "query": query })).await;
        assert!(answer.body["errors"].is_null(), "{}", answer.body);
        answer.body["data"].clone()
    };
    let alice = apps.alice;
    let query = format!("{{ accountAppPasswords(account: \"{alice}\") {{ items {{ id name lastUsedAt }} }} }}");
    let listed = graphql(query).await;
    let id = listed["accountAppPasswords"]["items"][0]["id"].as_str().unwrap();
    graphql(format!("mutation {{ removeAccountAppPassword(account: \"{alice}\", id: \"{id}\") }}")).await;
    assert!(!gets_in(&apps, &secret).await);
    let secret = apps.identity.add_app_password(apps.alice, "Phone", "test").await.unwrap().1;
    graphql(format!("mutation {{ removeAccountAppPasswords(account: \"{alice}\") }}")).await;
    assert!(!gets_in(&apps, &secret).await);
}

/// An app password asked for in a session that ends meanwhile – with a new password, say – is not made.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn no_app_password_from_a_session_that_ended(pool: PgPool) {
    use kernoid_store::events::{AggregateId, aggregate::Aggregate as _};
    let apps = Apps::new(&pool).await;
    let instance = apps.identity.account(apps.alice).await.unwrap().instance;
    let client = kernoid_accounts::session::ClientMeta::default();
    let session = apps.identity.create_session(instance, "alice@firma.de", PASSWORD, None, &client).await.unwrap();
    // The account is being changed: whoever makes the app password waits, its session already looked at.
    let mut change = pool.begin().await.unwrap();
    let account = AggregateId::new(instance, kernoid_accounts::account::Account::TYPE, apps.alice.to_string());
    kernoid_store::events::lock(&mut change, &account).await.unwrap();
    let (identity, token) = (apps.identity.clone(), session.token.clone());
    let made = tokio::spawn(async move { identity.add_own_app_password(instance, &token, "Mine").await });
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    apps.identity.terminate_session(instance, &session.token).await.unwrap();
    change.commit().await.unwrap();
    assert!(made.await.unwrap().is_err());
    assert!(apps.identity.app_passwords(apps.alice).await.unwrap().is_empty());
}

// SPDX-License-Identifier: AGPL-3.0-or-later
//! The keys of accounts and the tenant's policy (KPR 0006, 4 and 8) against PostgreSQL; set `DATABASE_URL` as for the
//! other crates' tests.

mod common;

use common::{WHO, identity, tenant_with};
use kernoid_accounts::{
    Address, Identity, IdentityError,
    logged_in::LoggedIn,
    openpgp::KeyCopy,
    session::ClientMeta,
    tenant::{E2ePolicy, E2eRule},
};
use kernoid_crypt::openpgp::{Kind, SecretKey};
use sqlx::PgPool;
use uuid::Uuid;

fn address(value: &str) -> Address {
    Address::parse(value).unwrap()
}

fn copy(label: &str) -> KeyCopy {
    let salt = label.starts_with("passkey:").then(|| vec![7; 32]);
    KeyCopy { label: label.to_owned(), protected: b"protected by the client".to_vec(), salt }
}

fn public(kind: Kind, addresses: &[&str]) -> Vec<u8> {
    SecretKey::generate(kind, addresses).unwrap().public().to_bytes().unwrap()
}

/// A session of the account that began just now.
async fn session(identity: &Identity, instance: Uuid, account: Uuid, name: &str) -> LoggedIn {
    const PASSWORD: &str = "correct horse battery staple";
    identity.set_password(account, PASSWORD, WHO).await.unwrap();
    let session = identity.create_session(instance, name, PASSWORD, None, &ClientMeta::default()).await.unwrap();
    LoggedIn::Session(session.id)
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn keys_are_added_retired_and_published(pool: PgPool) {
    let identity = identity(pool);
    let (instance, tenant) = tenant_with(&identity, "login.firma.de", &["firma.de"]).await;
    let alice = identity.add_account(tenant, &address("alice@firma.de"), "Alice", WHO).await.unwrap();
    let login = session(&identity, instance, alice, "alice@firma.de").await;
    let login = Some(&login);

    // Only the account's own addresses, and never without a copy.
    let foreign = public(Kind::Pqc, &["alice@firma.de", "mallory@example.org"]);
    assert!(matches!(
        identity
            .add_openpgp_key(alice, &foreign, vec![copy("recovery")], login, WHO)
            .await
            .map_err(IdentityError::into_cause),
        Err(IdentityError::Refused(_))
    ));
    let first = public(Kind::Pqc, &["alice@firma.de"]);
    assert!(matches!(
        identity.add_openpgp_key(alice, &first, vec![], login, WHO).await.map_err(IdentityError::into_cause),
        Err(IdentityError::Refused(_))
    ));
    assert!(matches!(
        identity
            .add_openpgp_key(alice, &first, vec![KeyCopy { salt: None, ..copy("passkey:abc") }], login, WHO)
            .await
            .map_err(IdentityError::into_cause),
        Err(IdentityError::Refused(_))
    ));
    let first = identity
        .add_openpgp_key(alice, &first, vec![copy("recovery"), copy("passkey:cred-1")], login, WHO)
        .await
        .unwrap();
    let keys = identity.openpgp_keys(alice).await.unwrap();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].kind, "pqc");
    assert_eq!(keys[0].copies.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["passkey:cred-1", "recovery"]);
    let published = identity.published_key(instance, &address("alice@firma.de")).await.unwrap().unwrap();
    assert_eq!(published.fingerprint, first);
    assert_eq!(identity.wkd_keys("firma.de", "Alice").await.unwrap(), std::slice::from_ref(&published.public_key));
    assert_eq!(identity.wkd_local_parts("firma.de").await.unwrap(), ["alice"]);

    // The last copy of the key in use stays; others go.
    identity.remove_openpgp_key_copy(alice, &first, "passkey:cred-1", login, WHO).await.unwrap();
    assert!(matches!(
        identity
            .remove_openpgp_key_copy(alice, &first, "recovery", login, WHO)
            .await
            .map_err(IdentityError::into_cause),
        Err(IdentityError::Refused(_))
    ));

    // Mail encryption needs a key; a new key retires the old one, which is no longer published.
    identity.set_mail_e2e(alice, true, login, WHO).await.unwrap();
    assert!(identity.e2e_settings(alice).await.unwrap().mail);
    let second = identity
        .add_openpgp_key(alice, &public(Kind::Compatible, &["alice@firma.de"]), vec![copy("recovery")], login, WHO)
        .await
        .unwrap();
    let keys = identity.openpgp_keys(alice).await.unwrap();
    assert_eq!((keys[0].fingerprint.as_str(), keys[0].retired_at.is_none()), (second.as_str(), true));
    assert!(keys[1].retired_at.is_some());
    assert_eq!(
        identity.published_key(instance, &address("alice@firma.de")).await.unwrap().unwrap().fingerprint,
        second
    );

    // Retiring the key in use switches mail encryption off.
    identity.retire_openpgp_key(alice, &second, login, WHO).await.unwrap();
    assert!(!identity.e2e_settings(alice).await.unwrap().mail);
    assert!(identity.published_key(instance, &address("alice@firma.de")).await.unwrap().is_none());
    assert!(identity.wkd_keys("firma.de", "alice").await.unwrap().is_empty());
    assert!(matches!(
        identity.set_mail_e2e(alice, true, login, WHO).await.map_err(IdentityError::into_cause),
        Err(IdentityError::Refused(_))
    ));
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn the_tenant_allows_requires_forbids_and_recovers(pool: PgPool) {
    let identity = identity(pool);
    let (instance, tenant) = tenant_with(&identity, "login.firma.de", &["firma.de"]).await;
    let bob = identity.add_account(tenant, &address("bob@firma.de"), "Bob", WHO).await.unwrap();
    let login = session(&identity, instance, bob, "bob@firma.de").await;
    let login = Some(&login);
    let key = public(Kind::Pqc, &["bob@firma.de"]);
    identity.add_openpgp_key(bob, &key, vec![copy("recovery")], login, WHO).await.unwrap();

    let forbidden = E2ePolicy { mail: E2eRule::Forbidden, ..E2ePolicy::default() };
    identity.set_e2e_policy(tenant, forbidden, WHO).await.unwrap();
    assert!(matches!(
        identity.set_mail_e2e(bob, true, login, WHO).await.map_err(IdentityError::into_cause),
        Err(IdentityError::Refused(_))
    ));

    let required = E2ePolicy { mail: E2eRule::Required, ..E2ePolicy::default() };
    identity.set_e2e_policy(tenant, required, WHO).await.unwrap();
    identity.set_mail_e2e(bob, true, login, WHO).await.unwrap();
    assert!(matches!(
        identity.set_mail_e2e(bob, false, login, WHO).await.map_err(IdentityError::into_cause),
        Err(IdentityError::Refused(_))
    ));

    // Recovery needs the tenant's key, then every new key brings the tenant's copy.
    let recovering = E2ePolicy { recovery: true, ..required };
    assert!(matches!(
        identity.set_e2e_policy(tenant, recovering, WHO).await.map_err(IdentityError::into_cause),
        Err(IdentityError::Refused(_))
    ));
    let recovery = identity.set_recovery_key(tenant, &public(Kind::Pqc, &["recovery@firma.de"]), WHO).await.unwrap();
    identity.set_e2e_policy(tenant, recovering, WHO).await.unwrap();
    let (policy, key) = identity.e2e_policy(tenant).await.unwrap();
    assert_eq!(policy, recovering);
    assert_eq!(key.unwrap().0, recovery);
    let next = public(Kind::Pqc, &["bob@firma.de"]);
    assert!(matches!(
        identity
            .add_openpgp_key(bob, &next, vec![copy("recovery")], login, WHO)
            .await
            .map_err(IdentityError::into_cause),
        Err(IdentityError::Refused(_))
    ));
    let next = identity.add_openpgp_key(bob, &next, vec![copy("recovery"), copy("tenant")], login, WHO).await.unwrap();
    assert!(matches!(
        identity.remove_openpgp_key_copy(bob, &next, "tenant", login, WHO).await.map_err(IdentityError::into_cause),
        Err(IdentityError::Refused(_))
    ));
}

/// What the log says about the keys: the event and what was logged in with.
async fn log(pool: &PgPool) -> Vec<(String, serde_json::Value)> {
    #[allow(clippy::disallowed_methods, reason = "only this test reads it so")]
    let events = sqlx::query_as::<_, (String, serde_json::Value)>(
        "SELECT event_type, payload FROM events WHERE event_type IN ('account.openpgp_key_added', 'account.openpgp_key_retired',
                              'account.mail_e2e_set')
         ORDER BY position",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    events.into_iter().map(|(kind, payload)| (kind, payload["login"].clone())).collect()
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn a_key_that_follows_another_needs_a_recent_session_of_its_account(pool: PgPool) {
    let identity = identity(pool.clone());
    let (instance, tenant) = tenant_with(&identity, "login.firma.de", &["firma.de"]).await;
    let alice = identity.add_account(tenant, &address("alice@firma.de"), "Alice", WHO).await.unwrap();
    let bob = identity.add_account(tenant, &address("bob@firma.de"), "Bob", WHO).await.unwrap();
    let own = session(&identity, instance, alice, "alice@firma.de").await;
    let foreign = session(&identity, instance, bob, "bob@firma.de").await;
    let app_password = Uuid::now_v7();
    let key = || public(Kind::Compatible, &["alice@firma.de"]);
    let add = async |login: Option<&LoggedIn>| {
        let added = identity.add_openpgp_key(alice, &key(), vec![copy("recovery")], login, WHO).await;
        added.map_err(IdentityError::into_cause)
    };

    let first = add(Some(&LoggedIn::AppPassword(app_password))).await.unwrap();
    // Neither what is no session, nor nobody at all, nor somebody else's session.
    let others = [None, Some(LoggedIn::AppPassword(app_password)), Some(LoggedIn::Family("f".into()))];
    for login in &others {
        assert!(matches!(add(login.as_ref()).await, Err(IdentityError::SessionRequired)), "{login:?}");
        let retired = identity.retire_openpgp_key(alice, &first, login.as_ref(), WHO).await;
        assert!(matches!(retired, Err(IdentityError::SessionRequired)), "{login:?}");
    }
    assert!(matches!(add(Some(&foreign)).await, Err(IdentityError::InvalidSession)));

    let second = add(Some(&own)).await.unwrap();
    for login in &others {
        let set = identity.set_mail_e2e(alice, true, login.as_ref(), WHO).await;
        assert!(matches!(set, Err(IdentityError::SessionRequired)), "{login:?}");
    }
    for on in [true, false, true] {
        identity.set_mail_e2e(alice, on, Some(&own), WHO).await.unwrap();
    }
    // Without a key in use mail is not encrypted either.
    identity.retire_openpgp_key(alice, &second, Some(&own), WHO).await.unwrap();
    // With none in use, too.
    assert!(matches!(add(Some(&others[1].clone().unwrap())).await, Err(IdentityError::SessionRequired)));

    let (added, retired) = ("account.openpgp_key_added".to_owned(), "account.openpgp_key_retired".to_owned());
    let set = "account.mail_e2e_set".to_owned();
    let session = serde_json::json!({ "kind": "session" });
    assert_eq!(
        log(&pool).await,
        [
            (added.clone(), serde_json::json!({ "kind": "app_password", "id": app_password })),
            (retired.clone(), session.clone()),
            (added, session.clone()),
            (set.clone(), session.clone()),
            (set.clone(), session.clone()),
            (set.clone(), session.clone()),
            (retired, session.clone()),
            (set, session),
        ]
    );
}

/// Whoever knows only the password of an account with a second factor puts no key in place of its own.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn a_password_alone_replaces_no_key_of_an_account_with_a_second_factor(pool: PgPool) {
    let identity = identity(pool.clone());
    let (instance, tenant) = tenant_with(&identity, "login.firma.de", &["firma.de"]).await;
    let alice = identity.add_account(tenant, &address("alice@firma.de"), "Alice", WHO).await.unwrap();
    let login = session(&identity, instance, alice, "alice@firma.de").await;
    let key = || public(Kind::Compatible, &["alice@firma.de"]);
    let first = identity.add_openpgp_key(alice, &key(), vec![copy("recovery")], Some(&login), WHO).await.unwrap();

    #[allow(clippy::disallowed_methods, reason = "a factor as the account would have it, without its secret")]
    sqlx::query("INSERT INTO account_totp (account_id, secret_sealed, confirmed_at) VALUES ($1, '', now())")
        .bind(alice)
        .execute(&pool)
        .await
        .unwrap();
    let added = identity.add_openpgp_key(alice, &key(), vec![copy("recovery")], Some(&login), WHO).await;
    assert!(matches!(added.map_err(IdentityError::into_cause), Err(IdentityError::MfaRequired)));
    let retired = identity.retire_openpgp_key(alice, &first, Some(&login), WHO).await;
    assert!(matches!(retired, Err(IdentityError::MfaRequired)));
}

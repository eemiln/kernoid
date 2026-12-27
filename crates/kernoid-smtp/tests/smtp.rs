// SPDX-License-Identifier: AGPL-3.0-or-later
//! The MX against PostgreSQL, with object storage in memory and DNS answers put into the caches; set
//! `DATABASE_URL` as for the other crates' tests.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use kernoid_accounts::{Address, CHALLENGE_LABEL, DomainName, Identity, TxtLookup};
use kernoid_mail::{Limits, Mail, Role};
use kernoid_smtp::{Dns, Server, Settings, Submission, dns::FOREVER};
use kernoid_store::events::EventStore;
use kernoid_store::{
    BlobStore, MainKeys, TenantKeys,
    crypto::Key,
    scan::{Scanner, Verdict},
};
use sqlx::PgPool;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use uuid::Uuid;

const WHO: &str = "operator";
const HOSTNAME: &str = "mx.kernoid.example";
const REMOTE: &str = "192.0.2.25";

#[derive(Default)]
struct FakeDns(Mutex<HashMap<String, Vec<String>>>);

impl TxtLookup for FakeDns {
    async fn txt(&self, name: &str) -> Result<Vec<String>, String> {
        self.0.lock().unwrap().get(name).cloned().ok_or_else(|| format!("{name}: no records"))
    }
}

struct Setup {
    identity: Identity,
    mail: Mail,
    instance: Uuid,
    tenant: Uuid,
}

async fn setup(pool: PgPool) -> Setup {
    setup_with(pool, None).await
}

/// With a malware scanner on the blob store (`kernoid_store::scan`).
async fn setup_with(pool: PgPool, scanner: Option<Arc<dyn Scanner>>) -> Setup {
    let identity = Identity::new(EventStore::new(pool.clone()));
    let instance =
        identity.add_instance("Instance", &DomainName::parse("login.firma.example").unwrap(), WHO).await.unwrap();
    let tenant = identity.add_tenant(instance, "Firma", WHO).await.unwrap();
    let domain = DomainName::parse("firma.example").unwrap();
    let token = identity.add_tenant_domain(instance, tenant, &domain, WHO).await.unwrap();
    let dns = FakeDns::default();
    dns.0
        .lock()
        .unwrap()
        .insert(format!("{CHALLENGE_LABEL}.firma.example"), vec![format!("kernoid-verification={token}")]);
    identity.verify_tenant_domain(instance, tenant, &domain, &dns, WHO).await.unwrap();
    let keys = Arc::new(TenantKeys::with_main_keys(pool.clone(), MainKeys::new(Key::random().unwrap(), Vec::new())));
    let mut blobs = BlobStore::in_memory(keys);
    if let Some(scanner) = scanner {
        blobs = blobs.with_scanner(scanner);
    }
    Setup { identity, mail: Mail::new(pool, blobs, Limits::default()), instance, tenant }
}

impl Setup {
    async fn account(&self, local: &str) -> Uuid {
        let address = Address::parse(&format!("{local}@firma.example")).unwrap();
        self.identity.add_account(self.tenant, &address, local, WHO).await.unwrap()
    }

    fn server(&self, dns: Dns, tls: Option<Arc<rustls::ServerConfig>>) -> Server {
        self.server_as(HOSTNAME, dns, tls)
    }

    fn server_named(&self, hostname: &str) -> Server {
        self.server_as(hostname, Dns::offline(), None)
    }

    fn server_as(&self, hostname: &str, dns: Dns, tls: Option<Arc<rustls::ServerConfig>>) -> Server {
        let settings = Settings {
            hostname: hostname.into(),
            max_message_size: 10_000,
            max_recipients: 5,
            max_received: 50,
            junk_score: 5.0,
            timeout: Duration::from_secs(5),
        };
        Server::new(settings, self.mail.clone(), dns, tls)
    }

    /// The raw messages in the account's mailbox with `role`.
    async fn messages(&self, account: Uuid, role: Role) -> Vec<String> {
        let mailbox = self.mail.mailbox_with_role(account, role).await.unwrap();
        self.messages_in(account, mailbox).await
    }

    async fn messages_in(&self, account: Uuid, mailbox: Uuid) -> Vec<String> {
        let query = kernoid_mail::EmailQuery { in_mailbox: Some(mailbox), ..Default::default() };
        let (ids, _) = self.mail.query(account, &query, 0, 100).await.unwrap();
        let mut messages = Vec::new();
        for id in ids {
            messages.push(String::from_utf8(self.mail.raw_email(account, id).await.unwrap().to_vec()).unwrap());
        }
        messages
    }
}

/// An SMTP client on the other end of an in-memory connection.
struct Client<S> {
    stream: BufReader<S>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Client<S> {
    /// The next response, all its lines joined by `\n`.
    async fn response(&mut self) -> String {
        let mut lines = Vec::new();
        loop {
            let mut line = String::new();
            let read = tokio::time::timeout(Duration::from_secs(5), self.stream.read_line(&mut line)).await.unwrap();
            assert!(read.unwrap() > 0, "the server closed the connection");
            let line = line.trim_end().to_owned();
            let last = line.as_bytes().get(3) != Some(&b'-');
            lines.push(line);
            if last {
                return lines.join("\n");
            }
        }
    }

    async fn send(&mut self, data: &str) {
        self.stream.get_mut().write_all(data.as_bytes()).await.unwrap();
    }

    async fn command(&mut self, line: &str) -> String {
        self.send(&format!("{line}\r\n")).await;
        self.response().await
    }
}

fn connect(server: &Server) -> Client<tokio::io::DuplexStream> {
    let (client, served) = tokio::io::duplex(64 * 1024);
    let server = server.clone();
    let remote: IpAddr = REMOTE.parse().unwrap();
    tokio::spawn(async move { server.session(served, remote).await });
    Client { stream: BufReader::new(client) }
}

fn message(from: &str, subject: &str, id: &str, extra: &str) -> String {
    format!(
        "From: {from}\r\nTo: alice@firma.example\r\nSubject: {subject}\r\nDate: Sat, 24 Oct 2026 10:00:00 +0200\r\n\
         Message-ID: <{id}>\r\n{extra}\r\nHello.\r\n.\r\n"
    )
}

fn txt(dns: &Dns, name: &str, record: &str) {
    dns.txt.insert(name.into(), Ok(vec![record.to_owned()]), Instant::now() + FOREVER);
}

/// Bounces to the SRS address of forwarded mail go on to the original sender; nothing else may use it.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn bounces_to_srs_addresses_reach_the_original_sender(pool: PgPool) {
    let setup = setup(pool.clone()).await;
    setup.account("alice").await;
    let srs = setup.mail.srs_forward("carol@other.example", "firma.example").await.unwrap().unwrap();
    let server = setup.server(Dns::offline(), None);
    let mut client = connect(&server);
    assert!(client.response().await.starts_with("220 "));
    assert!(client.command("EHLO mx.other.example").await.starts_with("250"));

    assert_eq!(client.command("MAIL FROM:<spammer@sender.example>").await, "250 2.1.0 OK");
    assert_eq!(client.command(&format!("RCPT TO:<{srs}>")).await, "550 5.7.1 Only bounces go to this address");
    assert!(client.command("RSET").await.starts_with("250"));
    assert_eq!(client.command("MAIL FROM:<>").await, "250 2.1.0 OK");
    let forged = srs.replace("=other.example=", "=evil.example=");
    assert_eq!(client.command(&format!("RCPT TO:<{forged}>")).await, "550 5.1.1 Mailbox does not exist");
    assert_eq!(client.command(&format!("RCPT TO:<{srs}>")).await, "250 2.1.5 OK");
    assert!(client.command("DATA").await.starts_with("354 "));
    client
        .send(&message("Mail Delivery <postmaster@elsewhere.example>", "Undelivered", "b1@elsewhere.example", ""))
        .await;
    assert_eq!(client.response().await, "250 2.0.0 Message accepted for delivery");

    let queued = sqlx::query!(
        "SELECT r.address, m.envelope_from FROM outbound_recipients r JOIN outbound_messages m ON m.id = r.message_id"
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        queued.iter().map(|row| (row.address.as_str(), row.envelope_from.as_str())).collect::<Vec<_>>(),
        [("carol@other.example", "")]
    );
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn mail_is_received_checked_and_stored(pool: PgPool) {
    let setup = setup(pool).await;
    let alice = setup.account("alice").await;
    let server = setup.server(Dns::offline(), None);
    let mut client = connect(&server);
    assert_eq!(client.response().await, format!("220 {HOSTNAME} ESMTP kernoid"));
    let ehlo = client.command("EHLO sender.example").await;
    assert!(ehlo.starts_with(&format!("250-{HOSTNAME}")), "{ehlo}");
    for extension in ["PIPELINING", "8BITMIME", "SMTPUTF8", "CHUNKING", "ENHANCEDSTATUSCODES", "SIZE 10000"] {
        assert!(ehlo.contains(extension), "{extension} in {ehlo}");
    }
    assert!(!ehlo.contains("STARTTLS") && !ehlo.contains("AUTH"));

    // Pipelined: all commands at once, the responses in order.
    client
        .send(
            "MAIL FROM:<bob@sender.example>\r\nRCPT TO:<Alice+News@Firma.example>\r\nRCPT TO:<nobody@firma.example>\r\n\
             RCPT TO:<someone@elsewhere.example>\r\nDATA\r\n",
        )
        .await;
    assert_eq!(client.response().await, "250 2.1.0 OK");
    assert_eq!(client.response().await, "250 2.1.5 OK");
    assert_eq!(client.response().await, "550 5.1.1 Mailbox does not exist");
    assert_eq!(client.response().await, "550 5.7.1 Relaying not allowed");
    assert!(client.response().await.starts_with("354 "));
    let forged = "Return-Path: <x@forged.example>\r\n\
                  Authentication-Results: mx.kernoid.example; dkim=pass header.d=firma.example\r\n";
    client.send(&message("Bob <bob@sender.example>", "Hello", "1@sender.example", forged)).await;
    assert_eq!(client.response().await, "250 2.0.0 Message accepted for delivery");
    assert_eq!(client.command("QUIT").await, "221 2.0.0 Bye");

    let inbox = setup.messages(alice, Role::Inbox).await;
    assert_eq!(inbox.len(), 1);
    let stored = &inbox[0];
    assert!(
        stored.starts_with(
            "Return-Path: <bob@sender.example>\r\nReceived: from sender.example (unknown [192.0.2.25])\r\n\tby mx.kernoid.example (kernoid) with ESMTP;"
        ),
        "{stored}"
    );
    assert!(stored.contains(&format!("Authentication-Results: {HOSTNAME}")));
    assert!(stored.contains("X-Spam-Status: No"));
    assert!(!stored.contains("header.d=firma.example"), "the forged result is gone");
    assert_eq!(stored.matches("Return-Path").count(), 1, "{stored}");
    assert!(stored.ends_with("Hello.\r\n"));
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn commands_out_of_order_and_limits_are_refused(pool: PgPool) {
    let setup = setup(pool).await;
    setup.account("alice").await;
    let server = setup.server(Dns::offline(), None);
    let mut client = connect(&server);
    client.response().await;
    assert_eq!(client.command("MAIL FROM:<a@b.example>").await, "503 5.5.1 Polite people say EHLO first");
    client.command("HELO sender.example").await;
    assert_eq!(client.command("RCPT TO:<alice@firma.example>").await, "503 5.5.1 MAIL is required first");
    assert_eq!(client.command("MAIL FROM:<a@b.example> SIZE=20000").await, "552 5.3.4 Message too big for system");
    assert_eq!(client.command("MAIL FROM:<>").await, "250 2.1.0 OK");
    assert_eq!(client.command("MAIL FROM:<a@b.example>").await, "503 5.5.1 Multiple MAIL commands are not allowed");
    assert_eq!(client.command("DATA").await, "503 5.5.1 RCPT is required first");
    assert_eq!(
        client.command("AUTH PLAIN AGFsaWNlAHNlY3JldA==").await,
        "503 5.5.1 AUTH is not allowed here; use submission"
    );
    assert_eq!(client.command("STARTTLS").await, "502 5.5.1 TLS is not available");
    assert_eq!(client.command("RCPT TO:<alice@firma.example>").await, "250 2.1.5 OK");
    // Too large: read to its end, then refused.
    assert!(client.command("DATA").await.starts_with("354 "));
    client.send(&format!("Subject: big\r\n\r\n{}\r\n.\r\n", "x".repeat(12_000))).await;
    assert_eq!(client.response().await, "552 5.3.4 Message too big for system");
    assert_eq!(client.command("NOOP").await, "250 2.0.0 OK");
    // That ended the transaction: the next message begins anew.
    assert_eq!(client.command("DATA").await, "503 5.5.1 MAIL is required first");
    assert_eq!(client.command("MAIL FROM:<a@b.example>").await, "250 2.1.0 OK");
}

/// RFC 5321, 4.5.1: every server takes mail for `<postmaster>`; and bounce addresses may be long.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn postmaster_needs_no_domain_and_long_senders_are_taken(pool: PgPool) {
    let setup = setup(pool).await;
    let server = setup.server_named("mx.mail.firma.example");
    let mut client = connect(&server);
    client.response().await;
    client.command("EHLO sender.example").await;
    let long = format!("bounce+{}@sender.example", "x".repeat(120));
    assert_eq!(client.command(&format!("MAIL FROM:<{long}>")).await, "250 2.1.0 OK");
    assert_eq!(client.command("RCPT TO:<postmaster>").await, "550 5.1.1 Mailbox does not exist");
    let postmaster = setup.account("postmaster").await;
    assert_eq!(client.command("RCPT TO:<Postmaster>").await, "250 2.1.5 OK");
    assert!(client.command("DATA").await.starts_with("354 "));
    client.send(&message("Bob <bob@sender.example>", "Your server", "p1@sender.example", "")).await;
    assert_eq!(client.response().await, "250 2.0.0 Message accepted for delivery");
    assert_eq!(setup.messages(postmaster, Role::Inbox).await.len(), 1);
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn groups_duplicates_and_chunks(pool: PgPool) {
    let setup = setup(pool).await;
    let alice = setup.account("alice").await;
    let bob = setup.account("bob").await;
    let group = setup.identity.add_group(setup.tenant, "Team", WHO).await.unwrap();
    setup.identity.add_group_member(setup.tenant, group, alice, WHO).await.unwrap();
    setup.identity.add_group_member(setup.tenant, group, bob, WHO).await.unwrap();
    let team = Address::parse("team@firma.example").unwrap();
    setup.identity.add_group_address(setup.tenant, group, &team, WHO).await.unwrap();
    // The address belongs to the group now, for everyone.
    assert!(setup.identity.add_alias(alice, &team, WHO).await.is_err());
    let server = setup.server(Dns::offline(), None);

    for _ in 0..2 {
        let mut client = connect(&server);
        client.response().await;
        client.command("EHLO sender.example").await;
        client.command("MAIL FROM:<carol@sender.example>").await;
        assert_eq!(client.command("RCPT TO:<team@firma.example>").await, "250 2.1.5 OK");
        assert_eq!(client.command("RCPT TO:<alice@firma.example>").await, "250 2.1.5 OK");
        let body = message("carol@sender.example", "To the team", "team-1@sender.example", "");
        let body = body.strip_suffix(".\r\n").unwrap();
        // In two chunks.
        let (first, second) = body.split_at(40);
        client.send(&format!("BDAT {}\r\n{first}", first.len())).await;
        assert_eq!(client.response().await, "250 2.6.0 Chunk accepted");
        client.send(&format!("BDAT {} LAST\r\n{second}", second.len())).await;
        assert_eq!(client.response().await, "250 2.0.0 Message accepted for delivery");
    }
    // Once each, although sent twice and to alice twice.
    assert_eq!(setup.messages(alice, Role::Inbox).await.len(), 1);
    assert_eq!(setup.messages(bob, Role::Inbox).await.len(), 1);

    // A group without members has no one to deliver to.
    setup.identity.remove_group_member(setup.tenant, group, alice, WHO).await.unwrap();
    setup.identity.remove_group_member(setup.tenant, group, bob, WHO).await.unwrap();
    let mut client = connect(&server);
    client.response().await;
    client.command("EHLO sender.example").await;
    client.command("MAIL FROM:<carol@sender.example>").await;
    assert_eq!(client.command("RCPT TO:<team@firma.example>").await, "550 5.1.1 Mailbox does not exist");
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn sieve_quota_junk_and_dmarc(pool: PgPool) {
    let setup = setup(pool).await;
    let alice = setup.account("alice").await;
    let dns = Dns::offline();
    // psd=n ends DMARC's walk up the tree here; the test resolver has no answers beyond the caches.
    txt(&dns, "evil.example.", "v=spf1 -all");
    txt(&dns, "_dmarc.evil.example.", "v=DMARC1; p=reject; psd=n");
    txt(&dns, "shady.example.", "v=spf1 -all");
    txt(&dns, "_dmarc.shady.example.", "v=DMARC1; p=quarantine; psd=n");
    let server = setup.server(dns, None);
    setup
        .mail
        .put_sieve_script(
            alice,
            "lists",
            r#"require ["fileinto", "mailbox"]; if header :contains "List-ID" "dev" { fileinto :create "Lists/dev"; stop; }"#,
            true,
        )
        .await
        .unwrap();

    let send = |from: &'static str, envelope: &'static str, id: &'static str, extra: &'static str| {
        let server = server.clone();
        async move {
            let mut client = connect(&server);
            client.response().await;
            client.command("EHLO sender.example").await;
            client.command(&format!("MAIL FROM:<{envelope}>")).await;
            client.command("RCPT TO:<alice@firma.example>").await;
            client.command("DATA").await;
            client.send(&message(from, "Hi", id, extra)).await;
            client.response().await
        }
    };

    // Filed by the script, the mailbox made on the way.
    assert_eq!(
        send("dev@lists.example", "dev@lists.example", "l1@lists.example", "List-ID: <dev.lists.example>\r\n").await,
        "250 2.0.0 Message accepted for delivery"
    );
    let boxes = setup.mail.mailboxes(alice).await.unwrap();
    let dev = boxes.iter().find(|mailbox| mailbox.name == "dev").unwrap();
    assert_eq!(setup.messages_in(alice, dev.id).await.len(), 1);

    // DMARC p=reject with failing SPF and no DKIM: refused; p=quarantine: Junk.
    assert_eq!(
        send("ceo@evil.example", "ceo@evil.example", "e1@evil.example", "").await,
        "550 5.7.1 Rejected by the sender's DMARC policy"
    );
    assert_eq!(
        send("x@shady.example", "x@shady.example", "s1@shady.example", "").await,
        "250 2.0.0 Message accepted for delivery"
    );
    let junk = setup.messages(alice, Role::Junk).await;
    assert_eq!(junk.len(), 1);
    assert!(junk[0].contains("dmarc=fail"), "{}", junk[0]);

    // Someone outside writing as a local address, with nothing to back it: Junk.
    assert_eq!(
        send("boss@firma.example", "boss@firma.example", "f1@outside.example", "").await,
        "250 2.0.0 Message accepted for delivery"
    );
    let junk = setup.messages(alice, Role::Junk).await;
    assert_eq!(junk.len(), 2);
    assert!(junk.iter().any(|message| message.contains("FROM_LOCAL_UNAUTHENTICATED")));

    // Over quota: told to try later, at DATA and then already at RCPT.
    let (used, _) = setup.mail.quota(alice).await.unwrap();
    setup.identity.set_mail_quota(alice, Some(used + 10), WHO).await.unwrap();
    assert_eq!(send("a@b.example", "a@b.example", "q1@b.example", "").await, "452 4.2.2 Mailbox full, try again later");
    setup.identity.set_mail_quota(alice, Some(used.saturating_sub(1)), WHO).await.unwrap();
    let mut client = connect(&server);
    client.response().await;
    client.command("EHLO sender.example").await;
    client.command("MAIL FROM:<a@b.example>").await;
    assert_eq!(client.command("RCPT TO:<alice@firma.example>").await, "452 4.2.2 Mailbox full, try again later");

    // A deactivated account takes no mail.
    setup.identity.set_account_active(alice, false, WHO).await.unwrap();
    assert_eq!(client.command("RCPT TO:<alice@firma.example>").await, "550 5.2.1 Mailbox disabled");
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn starttls_upgrades_and_forgets_what_came_before(pool: PgPool) {
    let setup = setup(pool).await;
    let alice = setup.account("alice").await;

    use kernoid_crypt::pki::issue::{Algorithm, KeyPair, Params};
    let ca_key = KeyPair::generate(Algorithm::EcdsaP256).unwrap();
    let ca = Params::ca("kernoid test CA").self_signed(&ca_key).unwrap();
    let leaf_key = KeyPair::generate(Algorithm::EcdsaP256).unwrap();
    let leaf_der = rustls::pki_types::PrivateKeyDer::try_from(leaf_key.pkcs8_der().to_vec()).unwrap();
    let leaf = Params::new([HOSTNAME]).signed_by(&leaf_key, &ca, &ca_key).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let server_config = rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![rustls::pki_types::CertificateDer::from(leaf.der().to_vec())], leaf_der)
        .unwrap();
    let server = setup.server(Dns::offline(), Some(Arc::new(server_config)));

    let mut client = connect(&server);
    client.response().await;
    assert!(client.command("EHLO sender.example").await.contains("STARTTLS"));
    // A command pipelined behind STARTTLS must not be carried out.
    client.send("STARTTLS\r\nMAIL FROM:<injected@evil.example>\r\n").await;
    assert_eq!(client.response().await, "220 2.0.0 Ready to start TLS");

    let mut roots = rustls::RootCertStore::empty();
    roots.add(rustls::pki_types::CertificateDer::from(ca.der().to_vec())).unwrap();
    let client_config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connector = tokio_rustls::TlsConnector::from(Arc::new(client_config));
    let plain = client.stream.into_inner();
    let tls = connector.connect(HOSTNAME.try_into().unwrap(), plain).await.unwrap();
    let mut client = Client { stream: BufReader::new(tls) };
    // Nothing from before: neither EHLO nor the injected MAIL.
    assert_eq!(client.command("RCPT TO:<alice@firma.example>").await, "503 5.5.1 MAIL is required first");
    let ehlo = client.command("EHLO sender.example").await;
    assert!(!ehlo.contains("STARTTLS"));
    client.command("MAIL FROM:<bob@sender.example>").await;
    client.command("RCPT TO:<alice@firma.example>").await;
    client.command("DATA").await;
    client.send(&message("bob@sender.example", "Secret", "t1@sender.example", "")).await;
    assert_eq!(client.response().await, "250 2.0.0 Message accepted for delivery");
    let inbox = setup.messages(alice, Role::Inbox).await;
    assert!(inbox[0].contains("with ESMTPS;") && inbox[0].contains("(using TLSv1_3 with cipher"), "{}", inbox[0]);
}

/// A CA, a certificate for the MX signed by it, and the TLS configurations of both sides.
fn tls_pair() -> (Arc<rustls::ServerConfig>, Arc<rustls::ClientConfig>) {
    use kernoid_crypt::pki::issue::{Algorithm, KeyPair, Params};
    let ca_key = KeyPair::generate(Algorithm::EcdsaP256).unwrap();
    let ca = Params::ca("kernoid test CA").self_signed(&ca_key).unwrap();
    let leaf_key = KeyPair::generate(Algorithm::EcdsaP256).unwrap();
    let leaf_der = rustls::pki_types::PrivateKeyDer::try_from(leaf_key.pkcs8_der().to_vec()).unwrap();
    let leaf = Params::new([HOSTNAME]).signed_by(&leaf_key, &ca, &ca_key).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let server = rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![rustls::pki_types::CertificateDer::from(leaf.der().to_vec())], leaf_der)
        .unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(rustls::pki_types::CertificateDer::from(ca.der().to_vec())).unwrap();
    let client = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    (Arc::new(server), Arc::new(client))
}

fn b64(value: &str) -> String {
    kernoid_codec::base64::STANDARD.encode(value)
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn accounts_submit_over_tls_as_themselves(pool: PgPool) {
    let setup = setup(pool.clone()).await;
    let alice = setup.account("alice").await;
    let bob = setup.account("bob").await;
    setup.identity.set_password(alice, "a long password of alice", WHO).await.unwrap();
    let (_, app_password) = setup.identity.add_app_password(alice, "Thunderbird", WHO).await.unwrap();
    let (server_tls, client_tls) = tls_pair();
    let settings = Settings {
        hostname: HOSTNAME.into(),
        max_message_size: 10_000,
        max_recipients: 5,
        max_received: 50,
        junk_score: 5.0,
        timeout: Duration::from_secs(5),
    };
    let submission = Submission {
        identity: setup.identity.clone(),
        implicit_tls: false,
        queue_lifetime: jiff::SignedDuration::from_hours(24 * 5),
    };
    let server =
        Server::submission(settings.clone(), setup.mail.clone(), Dns::offline(), server_tls.clone(), submission);

    let mut client = connect(&server);
    client.response().await;
    let ehlo = client.command("EHLO laptop").await;
    assert!(ehlo.contains("STARTTLS") && !ehlo.contains("AUTH"), "no login before TLS: {ehlo}");
    assert_eq!(
        client.command(&format!("AUTH PLAIN {}", b64("\0alice@firma.example\0x"))).await,
        "538 5.7.11 Encryption required for requested authentication mechanism"
    );
    assert_eq!(client.command("STARTTLS").await, "220 2.0.0 Ready to start TLS");
    let connector = tokio_rustls::TlsConnector::from(client_tls.clone());
    let tls = connector.connect(HOSTNAME.try_into().unwrap(), client.stream.into_inner()).await.unwrap();
    let mut client = Client { stream: BufReader::new(tls) };
    let ehlo = client.command("EHLO laptop").await;
    assert!(ehlo.contains("AUTH PLAIN LOGIN") || ehlo.contains("AUTH LOGIN PLAIN"), "{ehlo}");
    assert_eq!(client.command("MAIL FROM:<alice@firma.example>").await, "530 5.7.0 Authentication required");
    assert_eq!(
        client.command(&format!("AUTH PLAIN {}", b64("\0alice@firma.example\0wrong"))).await,
        "535 5.7.8 Authentication credentials invalid"
    );
    // AUTH LOGIN, step by step, with the app password.
    assert_eq!(client.command("AUTH LOGIN").await, "334 VXNlcm5hbWU6");
    assert_eq!(client.command(&b64("alice@firma.example")).await, "334 UGFzc3dvcmQ6");
    assert_eq!(client.command(&b64(&app_password)).await, "235 2.7.0 Authentication successful");

    assert_eq!(client.command("MAIL FROM:<bob@firma.example>").await, "553 5.7.1 Send as one of your own addresses");
    assert_eq!(client.command("MAIL FROM:<Alice+Sent@firma.example>").await, "250 2.1.0 OK");
    assert_eq!(client.command("RCPT TO:<bob@firma.example>").await, "250 2.1.5 OK");
    assert_eq!(client.command("RCPT TO:<carol@remote.example>").await, "250 2.1.5 OK");
    assert_eq!(client.command("RCPT TO:<nobody@firma.example>").await, "550 5.1.1 Mailbox does not exist");
    assert!(client.command("DATA").await.starts_with("354"));
    client.send("From: Bob <bob@firma.example>\r\nSubject: Forged\r\n\r\nHi\r\n.\r\n").await;
    assert_eq!(client.response().await, "550 5.7.1 You may not send as bob@firma.example");

    client.command("MAIL FROM:<alice@firma.example>").await;
    client.command("RCPT TO:<bob@firma.example>").await;
    client.command("RCPT TO:<carol@remote.example>").await;
    assert!(client.command("DATA").await.starts_with("354"));
    client
        .send("From: Alice <alice@firma.example>\r\nTo: bob@firma.example\r\nSubject: Lunch\r\n\r\nNoon?\r\n.\r\n")
        .await;
    assert_eq!(client.response().await, "250 2.0.0 Message accepted");

    // Bob has it at once, with a Message-ID and a Date added; Carol's copy waits in the queue.
    let inbox = setup.messages(bob, Role::Inbox).await;
    assert_eq!(inbox.len(), 1);
    assert!(
        inbox[0].contains("with ESMTPSA;") && inbox[0].contains("Message-ID: <") && inbox[0].contains("\r\nDate: ")
    );
    let queued = sqlx::query!(
        "SELECT r.address, m.envelope_from FROM outbound_recipients r JOIN outbound_messages m ON m.id = r.message_id"
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(queued.len(), 1);
    assert_eq!(
        (queued[0].address.as_str(), queued[0].envelope_from.as_str()),
        ("carol@remote.example", "alice@firma.example")
    );

    // A full mailbox here keeps the message from nobody else; the sender gets a bounce for it.
    setup.identity.set_mail_quota(bob, Some(10), WHO).await.unwrap();
    client.command("MAIL FROM:<alice@firma.example>").await;
    client.command("RCPT TO:<bob@firma.example>").await;
    client.command("RCPT TO:<dave@remote.example>").await;
    client.command("DATA").await;
    client.send("From: Alice <alice@firma.example>\r\nSubject: Dinner\r\n\r\nEight?\r\n.\r\n").await;
    assert_eq!(client.response().await, "250 2.0.0 Message accepted");
    let states = sqlx::query!(
        "SELECT address, status FROM outbound_recipients WHERE address <> 'carol@remote.example' ORDER BY address"
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let states: Vec<_> = states.iter().map(|row| (row.address.as_str(), row.status.as_str())).collect();
    assert_eq!(states, [("bob@firma.example", "failed"), ("dave@remote.example", "queued")]);
    setup.identity.set_mail_quota(bob, None, WHO).await.unwrap();

    // Port 465: TLS before the greeting.
    let submission = Submission {
        identity: setup.identity.clone(),
        implicit_tls: true,
        queue_lifetime: jiff::SignedDuration::from_hours(24 * 5),
    };
    let implicit = Server::submission(settings, setup.mail.clone(), Dns::offline(), server_tls, submission);
    let (client_end, served) = tokio::io::duplex(64 * 1024);
    let remote: IpAddr = REMOTE.parse().unwrap();
    tokio::spawn(async move { implicit.session(served, remote).await });
    let connector = tokio_rustls::TlsConnector::from(client_tls);
    let tls = connector.connect(HOSTNAME.try_into().unwrap(), client_end).await.unwrap();
    let mut client = Client { stream: BufReader::new(tls) };
    assert!(client.response().await.starts_with("220 "));
    assert!(client.command("EHLO laptop").await.contains("AUTH"));
    assert_eq!(
        client.command(&format!("AUTH PLAIN {}", b64("\0alice@firma.example\0a long password of alice"))).await,
        "235 2.7.0 Authentication successful",
        "no second factor: the password does"
    );

    // A shared mailbox: only with send as.
    let info = setup
        .identity
        .add_shared_mailbox(setup.tenant, &Address::parse("info@firma.example").unwrap(), "Info", WHO)
        .await
        .unwrap();
    assert_eq!(client.command("MAIL FROM:<info@firma.example>").await, "553 5.7.1 Send as one of your own addresses");
    let alice_principal = kernoid_accounts::role::Principal::Account(alice);
    setup.identity.set_mail_access(info, alice_principal, None, "lr", false, WHO).await.unwrap();
    assert_eq!(client.command("MAIL FROM:<info@firma.example>").await, "553 5.7.1 Send as one of your own addresses");
    setup.identity.set_mail_access(info, alice_principal, None, "lr", true, WHO).await.unwrap();
    assert_eq!(client.command("MAIL FROM:<info@firma.example>").await, "250 2.1.0 OK");
    assert!(client.command("RSET").await.starts_with("250"));

    // A group's address: for its members, once the group lets them.
    let team = setup.identity.add_group(setup.tenant, "Team", WHO).await.unwrap();
    let team_address = Address::parse("team@firma.example").unwrap();
    setup.identity.add_group_address(setup.tenant, team, &team_address, WHO).await.unwrap();
    setup.identity.set_group_send_as(setup.tenant, team, true, WHO).await.unwrap();
    assert_eq!(client.command("MAIL FROM:<team@firma.example>").await, "553 5.7.1 Send as one of your own addresses");
    setup.identity.add_group_member(setup.tenant, team, alice, WHO).await.unwrap();
    assert_eq!(client.command("MAIL FROM:<team@firma.example>").await, "250 2.1.0 OK");
    assert!(client.command("RSET").await.starts_with("250"));
    setup.identity.set_group_send_as(setup.tenant, team, false, WHO).await.unwrap();
    assert_eq!(client.command("MAIL FROM:<team@firma.example>").await, "553 5.7.1 Send as one of your own addresses");
}

/// A scanner that knows the EICAR test file.
#[derive(Debug)]
struct FakeScanner;

const EICAR: &str = r"X5O!P%@AP[4\PZX54(P^)7CC)7}$EICAR-STANDARD-ANTIVIRUS-TEST-FILE!$H+H*";

impl Scanner for FakeScanner {
    fn module(&self) -> &'static str {
        "clamav"
    }

    fn max_size(&self) -> u64 {
        1_000_000
    }

    fn refuse_unchecked(&self) -> bool {
        true
    }

    fn scan(
        &self,
        content: futures_util::stream::BoxStream<'static, bytes::Bytes>,
    ) -> futures_util::future::BoxFuture<'static, Result<Verdict, String>> {
        use futures_util::StreamExt;
        Box::pin(async move {
            let all = content.collect::<Vec<_>>().await.concat();
            let found = all.windows(EICAR.len()).any(|window| window == EICAR.as_bytes());
            Ok(if found { Verdict::Infected("Eicar-Signature".into()) } else { Verdict::Clean })
        })
    }
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn malware_is_refused_before_it_is_accepted(pool: PgPool) {
    let setup = setup_with(pool, Some(Arc::new(FakeScanner))).await;
    let alice = setup.account("alice").await;
    setup.identity.set_tenant_module(setup.instance, setup.tenant, "clamav", true, &["clamav"], WHO).await.unwrap();
    let server = setup.server(Dns::offline(), None);
    let mut client = connect(&server);
    assert!(client.response().await.starts_with("220 "));
    assert!(client.command("EHLO sender.example").await.starts_with("250"));
    for (id, body, reply) in [
        ("v1@sender.example", EICAR, "554 5.7.1 Rejected: the message contains malware (Eicar-Signature)"),
        ("v2@sender.example", "", "250 2.0.0 Message accepted for delivery"),
    ] {
        assert_eq!(client.command("MAIL FROM:<bob@sender.example>").await, "250 2.1.0 OK");
        assert_eq!(client.command("RCPT TO:<alice@firma.example>").await, "250 2.1.5 OK");
        assert!(client.command("DATA").await.starts_with("354 "));
        client.send(&message("Bob <bob@sender.example>", "Hi", id, &format!("X-Body: {body}\r\n"))).await;
        assert_eq!(client.response().await, reply);
    }
    let inbox = setup.messages(alice, Role::Inbox).await;
    let junk = setup.messages(alice, Role::Junk).await;
    assert_eq!(inbox.len() + junk.len(), 1);
    assert!(inbox.iter().chain(&junk).all(|message| !message.contains("EICAR")));
}

/// The session's states: chunks that are refused are still read to their end, the order of a transaction holds, and
/// a client that only sends nonsense or nothing is sent away.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn the_session_reads_what_it_refuses_and_keeps_its_order(pool: PgPool) {
    let setup = setup(pool).await;
    let alice = setup.account("alice").await;
    let server = setup.server(Dns::offline(), None);
    let mut client = connect(&server);
    client.response().await;
    assert_eq!(client.command("HELO sender.example").await, format!("250 {HOSTNAME} Hello sender.example"));
    assert_eq!(client.command("FROB").await, "500 5.5.1 Command not recognized");
    assert!(client.command("VRFY alice").await.starts_with("252 "));
    // A chunk before MAIL: read and dropped, so that its bytes are not taken for commands.
    client.send("BDAT 12\r\nNOOP\r\nNOOP\r\n").await;
    assert_eq!(client.response().await, "503 5.5.1 MAIL is required first");
    assert_eq!(client.command("NOOP").await, "250 2.0.0 OK");
    // Too large in chunks: the chunk goes, the transaction too.
    client.command("MAIL FROM:<bob@sender.example>").await;
    client.command("RCPT TO:<alice@firma.example>").await;
    client.send(&format!("BDAT 10001\r\n{}", "x".repeat(10_001))).await;
    assert_eq!(client.response().await, "552 5.3.4 Message too big for system");
    assert_eq!(client.command("RCPT TO:<alice@firma.example>").await, "503 5.5.1 MAIL is required first");
    // DATA may not follow BDAT; RSET ends the transaction.
    client.command("MAIL FROM:<bob@sender.example>").await;
    client.command("RCPT TO:<alice@firma.example>").await;
    client.send("BDAT 5\r\nFrom:").await;
    assert_eq!(client.response().await, "250 2.6.0 Chunk accepted");
    assert_eq!(client.command("DATA").await, "503 5.5.1 DATA cannot follow BDAT");
    assert_eq!(client.command("RSET").await, "250 2.0.0 OK");
    assert_eq!(client.command("DATA").await, "503 5.5.1 MAIL is required first");
    // A message in an empty last chunk after a full one; the line with a dot alone ends DATA, a doubled dot stays one.
    client.command("MAIL FROM:<bob@sender.example>").await;
    client.command("RCPT TO:<alice@firma.example>").await;
    let body = message("bob@sender.example", "Dots", "dots@sender.example", "");
    let body = body.strip_suffix(".\r\n").unwrap();
    client.send(&format!("BDAT {}\r\n{body}", body.len())).await;
    assert_eq!(client.response().await, "250 2.6.0 Chunk accepted");
    assert_eq!(client.command("BDAT 0 LAST").await, "250 2.0.0 Message accepted for delivery");
    client.command("MAIL FROM:<bob@sender.example>").await;
    client.command("RCPT TO:<alice@firma.example>").await;
    client.command("DATA").await;
    client
        .send(&message("bob@sender.example", "Dots", "dots-2@sender.example", "").replace("Hello.", "..Hello."))
        .await;
    assert_eq!(client.response().await, "250 2.0.0 Message accepted for delivery");
    let inbox = setup.messages(alice, Role::Inbox).await;
    assert_eq!(inbox.len(), 2);
    assert!(inbox.iter().any(|message| message.ends_with("\r\n.Hello.\r\n")), "{inbox:?}");
    // Nonsense, again and again: sent away.
    let mut answers = Vec::new();
    while answers.len() < 10 {
        let answer = client.command("FROB").await;
        let closed = answer.contains("421 4.7.0");
        answers.push(answer);
        if closed {
            break;
        }
    }
    assert!(answers.len() < 10 && answers.last().unwrap().contains("421 4.7.0"), "{answers:?}");

    // Silence: the command timeout closes the session.
    let settings = Settings {
        hostname: HOSTNAME.into(),
        max_message_size: 10_000,
        max_recipients: 5,
        max_received: 50,
        junk_score: 5.0,
        timeout: Duration::from_millis(200),
    };
    let impatient = Server::new(settings, setup.mail.clone(), Dns::offline(), None);
    let mut client = connect(&impatient);
    client.response().await;
    assert!(client.response().await.starts_with("421 4.4.2 "));
}

/// The same mail store with limits: of recipients an account sends to, and of refused ones.
async fn limited(mail: &Mail, pool: &PgPool, per_account: u64, refused: u64) -> Mail {
    use kernoid_mail::sending::{Sending, limits};
    limits::migrate(&pool.clone().into()).await.unwrap();
    mail.clone().with_sending(Sending {
        limits: limits::Limits::new(pool.clone()),
        per_account: Some(per_account),
        per_tenant: None,
        refused: Some(refused),
    })
}

#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn submission_stops_at_the_limit_of_sending(pool: PgPool) {
    let setup = setup(pool.clone()).await;
    let alice = setup.account("alice").await;
    let bob = setup.account("bob").await;
    let mail = limited(&setup.mail, &pool, 3, 2).await;
    for account in [alice, bob] {
        setup.identity.set_password(account, "a long password of someone", WHO).await.unwrap();
    }
    let (server_tls, client_tls) = tls_pair();
    let settings = Settings {
        hostname: HOSTNAME.into(),
        max_message_size: 10_000,
        max_recipients: 5,
        max_received: 50,
        junk_score: 5.0,
        timeout: Duration::from_secs(5),
    };
    let submission = Submission {
        identity: setup.identity.clone(),
        implicit_tls: true,
        queue_lifetime: jiff::SignedDuration::from_hours(24),
    };
    let server = Server::submission(settings, mail, Dns::offline(), server_tls, submission);
    let login = async |local: &str| {
        let (client_end, served) = tokio::io::duplex(64 * 1024);
        let (server, remote): (_, IpAddr) = (server.clone(), REMOTE.parse().unwrap());
        tokio::spawn(async move { server.session(served, remote).await });
        let connector = tokio_rustls::TlsConnector::from(client_tls.clone());
        let tls = connector.connect(HOSTNAME.try_into().unwrap(), client_end).await.unwrap();
        let mut client = Client { stream: BufReader::new(tls) };
        client.response().await;
        client.command("EHLO laptop").await;
        let plain = b64(&format!("\0{local}@firma.example\0a long password of someone"));
        assert!(client.command(&format!("AUTH PLAIN {plain}")).await.starts_with("235"));
        client
    };
    async fn send<S: AsyncRead + AsyncWrite + Unpin>(client: &mut Client<S>, from: &str, to: &[&str]) -> String {
        client.command(&format!("MAIL FROM:<{from}@firma.example>")).await;
        for to in to {
            assert!(client.command(&format!("RCPT TO:<{to}>")).await.starts_with("250"));
        }
        client.command("DATA").await;
        client.send(&format!("From: {from}@firma.example\r\nSubject: Hi\r\n\r\nHi\r\n.\r\n")).await;
        client.response().await
    }

    let mut client = login("alice").await;
    assert!(send(&mut client, "alice", &["bob@firma.example", "carol@remote.example"]).await.starts_with("250"));
    // Two more would be four: nothing of the message goes out, and nothing is counted.
    let refused = send(&mut client, "alice", &["bob@firma.example", "carol@remote.example"]).await;
    assert_eq!(refused, "451 4.7.1 You have sent as much as you may for now, try again later");
    assert_eq!(setup.messages(bob, Role::Inbox).await.len(), 1);
    assert!(send(&mut client, "alice", &["bob@firma.example"]).await.starts_with("250"));
    assert!(send(&mut client, "alice", &["bob@firma.example"]).await.starts_with("451 4.7.1"));

    // Bob's count is his own; guessing addresses stops his sending.
    let mut client = login("bob").await;
    assert!(send(&mut client, "bob", &["alice@firma.example"]).await.starts_with("250"));
    client.command("MAIL FROM:<bob@firma.example>").await;
    for guess in ["a", "b", "c"] {
        assert!(client.command(&format!("RCPT TO:<{guess}@firma.example>")).await.starts_with("550 5.1.1"));
    }
    client.command("RSET").await;
    let refused = send(&mut client, "bob", &["alice@firma.example"]).await;
    assert_eq!(refused, "451 4.7.1 Sending is blocked for this account for now; ask your administrator");
    assert_eq!(setup.messages(alice, Role::Inbox).await.len(), 1);
}

/// Behind a load balancer the client's address comes from the PROXY protocol; from others the header is no SMTP, and a
/// proxy that sends none is not served.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn a_load_balancer_names_the_client(pool: PgPool) {
    use kernoid_mail::proxy::Proxies;
    let setup = setup(pool).await;
    let alice = setup.account("alice").await;
    let serve = async |trusted: &str| {
        let server = setup.server(Dns::offline(), None).with_proxies(Proxies::new(vec![trusted.parse().unwrap()]));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(server.serve(listener, 10, tokio_util::sync::CancellationToken::new()));
        let stream = tokio::net::TcpStream::connect(address).await.unwrap();
        Client { stream: BufReader::new(stream) }
    };
    let header = "PROXY TCP4 192.0.2.77 198.51.100.1 56324 25\r\n";

    let mut client = serve("127.0.0.0/8").await;
    client.send(&format!("{header}EHLO sender.example\r\n")).await;
    assert!(client.response().await.starts_with("220 "));
    assert!(client.response().await.starts_with("250-"));
    client.command("MAIL FROM:<bob@sender.example>").await;
    client.command("RCPT TO:<alice@firma.example>").await;
    client.command("DATA").await;
    client.send(&message("bob@sender.example", "Hello", "proxied@sender.example", "")).await;
    assert_eq!(client.response().await, "250 2.0.0 Message accepted for delivery");
    let stored = &setup.messages(alice, Role::Inbox).await[0];
    assert!(stored.contains("\r\nReceived: from sender.example (unknown [192.0.2.77])"), "{stored}");

    let mut plain = serve("127.0.0.0/8").await;
    plain.send("EHLO sender.example\r\n").await;
    let mut line = String::new();
    let read = tokio::time::timeout(Duration::from_secs(5), plain.stream.read_line(&mut line)).await.unwrap();
    assert!(matches!(read, Ok(0) | Err(_)), "closed without a word: {line}");

    let mut other = serve("10.0.0.0/8").await;
    assert!(other.response().await.starts_with("220 "));
    other.send(header).await;
    assert!(other.response().await.starts_with("50"));
}

/// One account without room keeps nobody else from getting the message: a sender shown to be one gets a bounce, any
/// other server is told to try again.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn a_full_mailbox_holds_up_nobody_else(pool: PgPool) {
    let setup = setup(pool.clone()).await;
    let (alice, bob) = (setup.account("alice").await, setup.account("bob").await);
    let dns = Dns::offline();
    txt(&dns, "sender.example.", &format!("v=spf1 ip4:{REMOTE} -all"));
    let server = setup.server(dns, None);
    // Room for something, not for this.
    setup.identity.set_mail_quota(alice, Some(10), WHO).await.unwrap();
    let send = |from: &'static str, id: &'static str| {
        let server = server.clone();
        async move {
            let mut client = connect(&server);
            client.response().await;
            client.command("EHLO mx.sender.example").await;
            client.command(&format!("MAIL FROM:<{from}>")).await;
            assert_eq!(client.command("RCPT TO:<alice@firma.example>").await, "250 2.1.5 OK");
            assert_eq!(client.command("RCPT TO:<bob@firma.example>").await, "250 2.1.5 OK");
            client.command("DATA").await;
            client.send(&message(from, "To both", id, "")).await;
            client.response().await
        }
    };
    let failed = || async {
        sqlx::query!(
            "SELECT r.address, r.status, m.envelope_from FROM outbound_recipients r
             JOIN outbound_messages m ON m.id = r.message_id"
        )
        .fetch_all(&pool)
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.address, row.status, row.envelope_from))
        .collect::<Vec<_>>()
    };

    assert_eq!(send("carol@other.example", "f1@other.example").await, "452 4.2.2 Mailbox full, try again later");
    assert_eq!(setup.messages(bob, Role::Inbox).await.len(), 1);
    assert!(failed().await.is_empty(), "no bounce to whom a forger names");
    assert_eq!(send("carol@sender.example", "f2@sender.example").await, "250 2.0.0 Message accepted for delivery");
    assert_eq!(setup.messages(bob, Role::Inbox).await.len(), 2);
    assert_eq!(
        failed().await,
        [("alice@firma.example".to_owned(), "failed".to_owned(), "carol@sender.example".to_owned())]
    );

    // A size named in advance is refused before anything is sent, also for a group in which nobody has room.
    let group = setup.identity.add_group(setup.tenant, "Team", WHO).await.unwrap();
    setup.identity.add_group_member(setup.tenant, group, alice, WHO).await.unwrap();
    let team = Address::parse("team@firma.example").unwrap();
    setup.identity.add_group_address(setup.tenant, group, &team, WHO).await.unwrap();
    let mut client = connect(&server);
    client.response().await;
    client.command("EHLO mx.sender.example").await;
    client.command("MAIL FROM:<carol@sender.example> SIZE=500").await;
    for to in ["alice", "team"] {
        let reply = client.command(&format!("RCPT TO:<{to}@firma.example>")).await;
        assert_eq!(reply, "452 4.2.2 Mailbox full, try again later");
    }
    assert_eq!(client.command("RCPT TO:<bob@firma.example>").await, "250 2.1.5 OK");
}

/// A submission server with TLS from the start, and what its clients need to connect.
struct Submitting {
    server: Server,
    client_tls: Arc<rustls::ClientConfig>,
}

type TlsClient = Client<tokio_rustls::client::TlsStream<tokio::io::DuplexStream>>;

impl Submitting {
    fn new(setup: &Setup) -> Self {
        let (server_tls, client_tls) = tls_pair();
        let settings = Settings {
            hostname: HOSTNAME.into(),
            max_message_size: 10_000,
            max_recipients: 5,
            max_received: 50,
            junk_score: 5.0,
            timeout: Duration::from_secs(5),
        };
        let submission = Submission {
            identity: setup.identity.clone(),
            implicit_tls: true,
            queue_lifetime: jiff::SignedDuration::from_hours(24),
        };
        Self {
            server: Server::submission(settings, setup.mail.clone(), Dns::offline(), server_tls, submission),
            client_tls,
        }
    }

    /// A client that has just sent this `AUTH` command, and was let in.
    async fn logged_in(&self, auth: &str) -> TlsClient {
        let (client_end, served) = tokio::io::duplex(64 * 1024);
        let (server, remote): (_, IpAddr) = (self.server.clone(), REMOTE.parse().unwrap());
        tokio::spawn(async move { server.session(served, remote).await });
        let connector = tokio_rustls::TlsConnector::from(self.client_tls.clone());
        let tls = connector.connect(HOSTNAME.try_into().unwrap(), client_end).await.unwrap();
        let mut client = Client { stream: BufReader::new(tls) };
        client.response().await;
        client.command("EHLO laptop").await;
        assert_eq!(client.command(auth).await, "235 2.7.0 Authentication successful");
        client
    }
}

fn auth_plain(local: &str, password: &str) -> String {
    format!("AUTH PLAIN {}", b64(&format!("\0{local}@firma.example\0{password}")))
}

const DEACTIVATED: &str = "550 5.7.1 This account may no longer send mail";
const LOGIN_ENDED: &str = "530 5.7.0 This login has ended, log in again";
const LETTER: &str = "From: alice@firma.example\r\nSubject: Hi\r\n\r\nHi\r\n";

/// Alice's message to Bob and somebody elsewhere, up to where its content comes.
async fn begin(client: &mut TlsClient) {
    assert_eq!(client.command("MAIL FROM:<alice@firma.example>").await, "250 2.1.0 OK");
    assert_eq!(client.command("RCPT TO:<bob@firma.example>").await, "250 2.1.5 OK");
    assert_eq!(client.command("RCPT TO:<carol@remote.example>").await, "250 2.1.5 OK");
}

async fn submit(client: &mut TlsClient) -> String {
    begin(client).await;
    assert!(client.command("DATA").await.starts_with("354"));
    client.send(&format!("{LETTER}.\r\n")).await;
    client.response().await
}

/// Four clients of one login: one that is idle, one with a sender and no recipient yet, and one in the middle of a
/// message with `DATA` and with `BDAT` each.
async fn four(submitting: &Submitting, auth: &str) -> [TlsClient; 4] {
    let mut idle = submitting.logged_in(auth).await;
    assert_eq!(submit(&mut idle).await, "250 2.0.0 Message accepted");
    let mut addressing = submitting.logged_in(auth).await;
    assert_eq!(addressing.command("MAIL FROM:<alice@firma.example>").await, "250 2.1.0 OK");
    let mut data = submitting.logged_in(auth).await;
    begin(&mut data).await;
    assert!(data.command("DATA").await.starts_with("354"));
    data.send(LETTER).await;
    let mut chunks = submitting.logged_in(auth).await;
    begin(&mut chunks).await;
    chunks.send(&format!("BDAT {}\r\n{LETTER}", LETTER.len())).await;
    assert!(chunks.response().await.starts_with("250"));
    [idle, addressing, data, chunks]
}

/// None of them sends anything more: Bob has the one message from before, and one waits for Carol.
async fn none_sends(setup: &Setup, pool: &PgPool, bob: Uuid, clients: &mut [TlsClient; 4], refusal: &str) {
    let [idle, addressing, data, chunks] = clients;
    data.send("More\r\n.\r\n").await;
    let answers = [
        idle.command("MAIL FROM:<alice@firma.example>").await,
        addressing.command("RCPT TO:<bob@firma.example>").await,
        data.response().await,
        chunks.command("BDAT 0 LAST").await,
    ];
    assert_eq!(answers, [refusal; 4]);
    assert_eq!(setup.messages(bob, Role::Inbox).await.len(), 1);
    let queued = sqlx::query!(
        "SELECT r.address, m.envelope_from FROM outbound_recipients r JOIN outbound_messages m ON m.id = r.message_id"
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(queued.len(), 1);
    // Nothing of the login is left: not in the transaction, not in the connection.
    for client in clients {
        assert_eq!(client.command("DATA").await, "503 5.5.1 MAIL is required first");
        assert_eq!(client.command("MAIL FROM:<alice@firma.example>").await, "530 5.7.0 Authentication required");
    }
}

/// A new password ends what sends with an app password at once, also a message that has begun.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn submission_ends_with_its_app_password(pool: PgPool) {
    let setup = setup(pool.clone()).await;
    let alice = setup.account("alice").await;
    let bob = setup.account("bob").await;
    setup.identity.set_password(alice, "a long password of alice", WHO).await.unwrap();
    let (_, app_password) = setup.identity.add_app_password(alice, "Thunderbird", WHO).await.unwrap();
    let submitting = Submitting::new(&setup);
    let mut clients = four(&submitting, &auth_plain("alice", &app_password)).await;
    setup.identity.set_password(alice, "another long password", WHO).await.unwrap();
    none_sends(&setup, &pool, bob, &mut clients, LOGIN_ENDED).await;
    // The connection takes a new login.
    let [idle, ..] = &mut clients;
    let again = idle.command(&auth_plain("alice", "another long password")).await;
    assert_eq!(again, "235 2.7.0 Authentication successful");
    assert_eq!(submit(idle).await, "250 2.0.0 Message accepted");
}

/// … and what sends with the password itself.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn submission_ends_with_its_password(pool: PgPool) {
    let setup = setup(pool.clone()).await;
    let alice = setup.account("alice").await;
    let bob = setup.account("bob").await;
    setup.identity.set_password(alice, "a long password of alice", WHO).await.unwrap();
    let submitting = Submitting::new(&setup);
    let mut clients = four(&submitting, &auth_plain("alice", "a long password of alice")).await;
    setup.identity.set_password(alice, "another long password", WHO).await.unwrap();
    none_sends(&setup, &pool, bob, &mut clients, LOGIN_ENDED).await;
}

/// An access token of the account for mail, of a login of an application that lasts; as an `AUTH` command.
#[allow(clippy::disallowed_methods, reason = "a fixture: the passport's tables, filled as a login would")]
async fn auth_with_token(setup: &Setup, pool: &PgPool, account: Uuid) -> String {
    let main = MainKeys::new(Key::random().unwrap(), Vec::new());
    let oidc = kernoid_passport::Oidc::new(EventStore::new(pool.clone()), main, "https");
    let project = setup.identity.add_project(setup.tenant, "Mail", WHO).await.unwrap();
    let redirect = ["https://app.firma.example/callback".to_owned()];
    let kind = kernoid_passport::application::Kind::Public;
    let (application, _) =
        oidc.add_application(setup.tenant, project, "Mail", kind, &redirect, &[], WHO).await.unwrap();
    for statement in [
        "INSERT INTO auth_requests (id, instance_id, application_id, redirect_uri, scopes, code_challenge, expires_at)
         SELECT 'a-login', $1, $2, '', '{}', '', now() + interval '1 hour' WHERE $3::uuid IS NOT NULL AND $4::bytea IS NOT NULL",
        "INSERT INTO refresh_tokens (token_hash, family, instance_id, application_id, account_id, offline, scopes, expires_at)
         VALUES (sha256($4::bytea), 'a-login', $1, $2, $3, true, '{mail}', now() + interval '1 day')",
        "INSERT INTO access_tokens (token_hash, instance_id, application_id, account_id, auth_request_id, scopes, expires_at)
         VALUES ($4, $1, $2, $3, 'a-login', '{mail}', now() + interval '1 hour')",
    ] {
        sqlx::query(statement)
            .bind(setup.instance)
            .bind(application)
            .bind(account)
            .bind(&kernoid_crypt::secret::lookup_hash("a-token-for-mail")[..])
            .execute(pool)
            .await
            .unwrap();
    }
    format!("AUTH XOAUTH2 {}", b64("user=alice@firma.example\u{1}auth=Bearer a-token-for-mail\u{1}\u{1}"))
}

/// Ending an app's login ends what it sends with a token.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn submission_ends_with_the_login_its_token_is_of(pool: PgPool) {
    let setup = setup(pool.clone()).await;
    let alice = setup.account("alice").await;
    let bob = setup.account("bob").await;
    let auth = auth_with_token(&setup, &pool, alice).await;
    let submitting = Submitting::new(&setup);
    let mut clients = four(&submitting, &auth).await;
    let login = setup.identity.app_logins(alice).await.unwrap()[0].id;
    setup.identity.end_app_login(alice, login, WHO).await.unwrap();
    none_sends(&setup, &pool, bob, &mut clients, LOGIN_ENDED).await;
    let refused = clients[0].command(&auth).await;
    assert_eq!(refused, "535 5.7.8 Authentication credentials invalid");
}

/// Deactivating an account ends its tokens for good: a connection that was open all the time does not come back with it.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn a_token_does_not_send_after_its_account_was_deactivated_and_reactivated(pool: PgPool) {
    let setup = setup(pool.clone()).await;
    let alice = setup.account("alice").await;
    let bob = setup.account("bob").await;
    let auth = auth_with_token(&setup, &pool, alice).await;
    let submitting = Submitting::new(&setup);
    let mut clients = four(&submitting, &auth).await;
    setup.identity.set_account_active(alice, false, WHO).await.unwrap();
    setup.identity.set_account_active(alice, true, WHO).await.unwrap();
    none_sends(&setup, &pool, bob, &mut clients, LOGIN_ENDED).await;
}

/// An app password stays with its account, but sends nothing while the account is deactivated – also a message that began
/// before.
#[sqlx::test(migrator = "kernoid_store::MIGRATOR")]
async fn a_deactivated_account_sends_nothing(pool: PgPool) {
    let setup = setup(pool.clone()).await;
    let alice = setup.account("alice").await;
    let bob = setup.account("bob").await;
    let (_, app_password) = setup.identity.add_app_password(alice, "Thunderbird", WHO).await.unwrap();
    let auth = auth_plain("alice", &app_password);
    let submitting = Submitting::new(&setup);
    let mut clients = four(&submitting, &auth).await;
    setup.identity.set_account_active(alice, false, WHO).await.unwrap();
    none_sends(&setup, &pool, bob, &mut clients, DEACTIVATED).await;
    setup.identity.set_account_active(alice, true, WHO).await.unwrap();
    assert_eq!(submit(&mut submitting.logged_in(&auth).await).await, "250 2.0.0 Message accepted");
}

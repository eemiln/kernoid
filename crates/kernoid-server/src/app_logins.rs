// SPDX-License-Identifier: AGPL-3.0-or-later
//! Logins of applications that keep a refresh token – kernoid's own apps and registered ones: for the account itself (the
//! account page) and for administrators of its tenant. Ending one ends its tokens at once.

use axum::{
    Json,
    extract::{Path, State},
    response::{IntoResponse, Response},
};
use kernoid_accounts::{AtMember, app_login::AppLogin};
use serde::Serialize;

use crate::{
    AppState, CurrentInstance, Problem,
    admin::{AdminSession, List, PageParams, PageQuery, id, no_content, part, respond, tenant::TenantHeader},
    graphql::DateTime,
    sessions,
};

#[derive(Debug, Serialize, utoipa::ToSchema, async_graphql::SimpleObject)]
#[graphql(name = "AppLogin")]
pub(crate) struct AppLoginView {
    pub(crate) id: String,
    application: String,
    application_name: String,
    /// What the application may reach, as it asked for it.
    scopes: Vec<String>,
    /// What the login was made with, as it calls itself: the browser, or a device that asked with a code. Not checked.
    user_agent: Option<String>,
    created_at: DateTime,
    /// When the application last renewed its tokens; it can work for an hour without.
    last_used_at: DateTime,
    /// When the login ends unless it is used before.
    expires_at: DateTime,
}

impl From<AppLogin> for AppLoginView {
    fn from(login: AppLogin) -> Self {
        Self {
            id: login.id.to_string(),
            application: login.application.to_string(),
            application_name: login.application_name,
            scopes: login.scopes,
            user_agent: login.user_agent,
            created_at: login.created_at.into(),
            last_used_at: login.last_used_at.into(),
            expires_at: login.expires_at.into(),
        }
    }
}

/// The logins of apps of one's own account that are still good, newest first.
#[utoipa::path(get, path = "/v1/account/app-logins", tag = "account", responses(
    (status = 200, body = [AppLoginView]),
    (status = 401, description = "no valid session", body = Problem),
))]
pub(crate) async fn own(
    State(state): State<AppState>,
    CurrentInstance(instance): CurrentInstance,
    sessions::SessionToken(token): sessions::SessionToken,
) -> Response {
    match state.identity.own_app_logins(instance.id, &token).await {
        Ok(list) => Json(list.into_iter().map(AppLoginView::from).collect::<Vec<_>>()).into_response(),
        Err(error) => sessions::problem(error),
    }
}

/// Ends all logins of apps of one's own account: their tokens are gone at once. Its sessions stay.
#[utoipa::path(delete, path = "/v1/account/app-logins", tag = "account", responses(
    (status = 204, description = "ended"),
    (status = 401, description = "no valid session", body = Problem),
))]
pub(crate) async fn end_all_own(
    State(state): State<AppState>,
    CurrentInstance(instance): CurrentInstance,
    sessions::SessionToken(token): sessions::SessionToken,
) -> Response {
    match state.identity.end_own_app_logins(instance.id, &token).await {
        Ok(()) => no_content(()),
        Err(error) => sessions::problem(error),
    }
}

/// Ends a login of an app of one's own account – e.g. on a device that is gone: its tokens are gone at once.
#[utoipa::path(delete, path = "/v1/account/app-logins/{id}", tag = "account", responses(
    (status = 204, description = "ended"),
    (status = 401, description = "no valid session", body = Problem),
    (status = 404, description = "no such login of this account", body = Problem),
))]
pub(crate) async fn end_own(
    State(state): State<AppState>,
    CurrentInstance(instance): CurrentInstance,
    sessions::SessionToken(token): sessions::SessionToken,
    Path(login): Path<String>,
) -> Response {
    let result = async {
        let login = id(&login, "the app's login")?;
        state.identity.end_own_app_login(instance.id, &token, login).await
    }
    .await;
    match result {
        Ok(()) => no_content(()),
        Err(error) => sessions::problem(error),
    }
}

/// The logins of an account's apps that are still good (needs `accounts.manage`).
#[utoipa::path(get, path = "/v1/accounts/{id}/app-logins", tag = "accounts", params(TenantHeader, PageParams),
    responses((status = 200, body = List<AppLoginView>), (status = 404, body = Problem)))]
pub(crate) async fn list(
    State(state): State<AppState>,
    AdminSession(admin): AdminSession,
    PageQuery(page): PageQuery,
    Path(account): Path<String>,
) -> Response {
    let result = async { state.identity.admin_app_logins(&admin, id(&account, "the account")?).await }.await;
    part::<AppLoginView, _>(&page, result, |view| view.id.clone())
}

/// Ends all logins of an account's apps: their tokens are gone at once. Its sessions stay (needs `accounts.manage` and
/// every permission the account holds).
#[utoipa::path(delete, path = "/v1/accounts/{id}/app-logins", tag = "accounts", params(TenantHeader),
    responses((status = 204), (status = 404, body = Problem)))]
pub(crate) async fn end_all(
    State(state): State<AppState>,
    AdminSession(admin): AdminSession,
    Path(account): Path<String>,
) -> Response {
    let result = async { state.identity.admin_end_app_logins(&admin, id(&account, "the account")?).await }.await;
    respond(result, no_content)
}

/// Ends one login of an account's app (needs `accounts.manage` and every permission the account holds).
#[utoipa::path(delete, path = "/v1/accounts/{id}/app-logins/{login}", tag = "accounts", params(TenantHeader),
    responses((status = 204), (status = 404, body = Problem)))]
pub(crate) async fn end(
    State(state): State<AppState>,
    AdminSession(admin): AdminSession,
    Path((account, login)): Path<(String, String)>,
) -> Response {
    let result = async {
        let (account, login) = (id(&account, "the account")?, id(&login, "the app's login").at("login")?);
        state.identity.admin_end_app_login(&admin, account, login).await
    }
    .await;
    respond(result, no_content)
}

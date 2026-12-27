// SPDX-License-Identifier: AGPL-3.0-or-later
//! App passwords: for mail programs, which log in with an address and a password and cannot ask for a second factor
//! (KPR 0002, 10.1) – of one's own account (`/v1/account/app-passwords`), and for administrators those of an account of
//! their tenant, to see and remove; only the account itself makes them here.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use kernoid_accounts::{AtMember, app_password::AppPasswordInfo};
use serde::{Deserialize, Serialize};

use crate::{
    AppState, CurrentInstance, Problem,
    admin::{AdminSession, List, PageParams, PageQuery, id, no_content, part, respond, tenant::TenantHeader},
    graphql::DateTime,
    sessions::{SessionToken, problem},
};

#[derive(Debug, Serialize, utoipa::ToSchema, async_graphql::SimpleObject)]
#[graphql(name = "AppPassword")]
pub(crate) struct AppPasswordView {
    pub(crate) id: String,
    name: String,
    created_at: DateTime,
    last_used_at: Option<DateTime>,
}

impl From<AppPasswordInfo> for AppPasswordView {
    fn from(info: AppPasswordInfo) -> Self {
        Self {
            id: info.id.to_string(),
            name: info.name,
            created_at: info.created_at.into(),
            last_used_at: info.last_used_at.map(Into::into),
        }
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct AppPasswordName {
    /// Which device or program it is for, e.g. "Thunderbird at home".
    name: String,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct AppPasswordCreated {
    id: String,
    /// The app password – shown this once.
    password: String,
}

/// The app passwords of one's own account (never the passwords themselves).
#[utoipa::path(get, path = "/v1/account/app-passwords", tag = "account", responses((status = 200, body = Vec<AppPasswordView>)))]
pub(crate) async fn list(
    State(state): State<AppState>,
    CurrentInstance(instance): CurrentInstance,
    SessionToken(token): SessionToken,
) -> Response {
    match state.identity.own_app_passwords(instance.id, &token).await {
        Ok(list) => Json(list.into_iter().map(AppPasswordView::from).collect::<Vec<_>>()).into_response(),
        Err(error) => problem(error),
    }
}

/// Makes an app password for one's own account (needs a recent login, with a second factor if the account has
/// one or its tenant requires one); the answer holds it, this once.
#[utoipa::path(post, path = "/v1/account/app-passwords", tag = "account", request_body = AppPasswordName, responses(
    (status = 201, body = AppPasswordCreated),
    (status = 401, description = "no recent login, or one without a second factor", body = Problem),
))]
pub(crate) async fn add(
    State(state): State<AppState>,
    CurrentInstance(instance): CurrentInstance,
    SessionToken(token): SessionToken,
    Json(body): Json<AppPasswordName>,
) -> Response {
    match state.identity.add_own_app_password(instance.id, &token, &body.name).await {
        Ok((id, password)) => {
            (StatusCode::CREATED, Json(AppPasswordCreated { id: id.to_string(), password })).into_response()
        }
        Err(error) => problem(error),
    }
}

/// Removes an app password of one's own account: the program using it can no longer log in.
#[utoipa::path(delete, path = "/v1/account/app-passwords/{id}", tag = "account", params(("id" = String, Path)), responses(
    (status = 204, description = "removed"),
    (status = 404, description = "no such app password", body = Problem),
))]
pub(crate) async fn remove(
    State(state): State<AppState>,
    CurrentInstance(instance): CurrentInstance,
    SessionToken(token): SessionToken,
    Path(id): Path<uuid::Uuid>,
) -> Response {
    match state.identity.remove_own_app_password(instance.id, &token, id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => problem(error),
    }
}

/// An account's app passwords, never the passwords themselves (needs `accounts.manage`).
#[utoipa::path(get, path = "/v1/accounts/{id}/app-passwords", tag = "accounts", params(TenantHeader, PageParams),
    responses((status = 200, body = List<AppPasswordView>), (status = 404, body = Problem)))]
pub(crate) async fn of_account(
    State(state): State<AppState>,
    AdminSession(admin): AdminSession,
    PageQuery(page): PageQuery,
    Path(account): Path<String>,
) -> Response {
    let result = async { state.identity.admin_app_passwords(&admin, id(&account, "the account")?).await }.await;
    part::<AppPasswordView, _>(&page, result, |view| view.id.clone())
}

/// Removes all app passwords of an account: the programs using them can no longer log in (needs `accounts.manage` and
/// every permission the account holds).
#[utoipa::path(delete, path = "/v1/accounts/{id}/app-passwords", tag = "accounts", params(TenantHeader),
    responses((status = 204), (status = 404, body = Problem)))]
pub(crate) async fn remove_all_of_account(
    State(state): State<AppState>,
    AdminSession(admin): AdminSession,
    Path(account): Path<String>,
) -> Response {
    let result = async { state.identity.admin_remove_app_passwords(&admin, id(&account, "the account")?).await }.await;
    respond(result, no_content)
}

/// Removes one app password of an account (needs `accounts.manage` and every permission the account holds).
#[utoipa::path(delete, path = "/v1/accounts/{id}/app-passwords/{app_password}", tag = "accounts", params(TenantHeader),
    responses((status = 204), (status = 404, body = Problem)))]
pub(crate) async fn remove_of_account(
    State(state): State<AppState>,
    AdminSession(admin): AdminSession,
    Path((account, app_password)): Path<(String, String)>,
) -> Response {
    let result = async {
        let app_password = id(&app_password, "the app password").at("app_password")?;
        state.identity.admin_remove_app_password(&admin, id(&account, "the account")?, app_password).await
    }
    .await;
    respond(result, no_content)
}

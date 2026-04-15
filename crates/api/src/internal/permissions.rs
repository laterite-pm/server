// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::web_auth::get_user_id;
use actix_web::{
    get,
    web::{self, Data, Query},
    HttpRequest, HttpResponse, Scope,
};
use serde::{Deserialize, Serialize, Serializer};

use laterite_core::{
    permissions::{project_scoped_permissions, SCOPED_PERMISSIONS},
    AppState,
};

pub fn permissions_router() -> Scope {
    web::scope("permissions").service(get_permissions)
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
enum GetPermissionsShape {
    Flat,
    Grouped,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
enum GetPermissionsScope {
    Global,
    Project,
}

#[derive(Deserialize)]
struct GetPermissionsParams {
    shape: Option<GetPermissionsShape>,
    scope: Option<GetPermissionsScope>,
}

struct GroupedPermissions<'a>(Vec<(&'a str, Vec<&'a str>)>);

impl Serialize for GroupedPermissions<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(group, perms)| (group, perms)))
    }
}

#[get("")]
pub async fn get_permissions(
    state: Data<AppState>,
    params: Query<GetPermissionsParams>,
    req: HttpRequest,
) -> HttpResponse {
    match get_user_id(&state, &req) {
        Ok(_) => (),
        Err(e) => return e,
    }

    let scoped: Vec<(&str, Vec<&str>)> = match params.scope {
        Some(GetPermissionsScope::Project) => project_scoped_permissions(),
        _ => SCOPED_PERMISSIONS
            .iter()
            .map(|(group, perms)| (*group, perms.to_vec()))
            .collect(),
    };

    match params.shape {
        Some(GetPermissionsShape::Grouped) => {
            HttpResponse::Ok().json(GroupedPermissions(scoped))
        }
        _ => {
            let flat: Vec<String> = scoped
                .into_iter()
                .flat_map(|(group, perms)| {
                    perms.into_iter().map(move |perm| format!("{group}:{perm}"))
                })
                .collect();
            HttpResponse::Ok().json(flat)
        }
    }
}

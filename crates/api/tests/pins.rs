// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod common;

use actix_web::http::StatusCode;
use common::Api;
use laterite_core::database::query::{col, Delete};
use serde_json::{json, Value};
use uuid::Uuid;

fn pin_ids(body: &Value) -> Vec<String> {
    body.as_array()
        .expect("pin list")
        .iter()
        .map(|row| row["pin_associated_id"].as_str().unwrap().to_string())
        .collect()
}

#[actix_web::test]
async fn creating_a_pin_requires_project_access_and_rejects_unknown_types() {
    let api = Api::new().await;
    let project = api.app.project().await;
    let missing = Uuid::new_v4();

    let outsider = api.app.user().await;
    let outsider_token = api.token(outsider).await;

    for target in [project, missing] {
        let (status, refused) = api
            .post(
                &outsider_token,
                "/internal/pins/create",
                json!({ "associated_id": target, "pin_type": "project" }),
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{target}: {refused}");
        assert_eq!(refused["error"], "insufficient-permissions");
    }

    let collaborator = api.app.user().await;
    api.app.collaborator(project, collaborator).await;
    let collaborator_token = api.token(collaborator).await;

    let (status, bad_type) = api
        .post(
            &collaborator_token,
            "/internal/pins/create",
            json!({ "associated_id": project, "pin_type": "task" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{bad_type}");

    let (status, created) = api
        .post(
            &collaborator_token,
            "/internal/pins/create",
            json!({ "associated_id": project, "pin_type": "project" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert!(created["pin_id"].as_i64().is_some(), "{created}");

    let global_reader = api.app.user().await;
    api.app.grant(global_reader, "projects:read", None).await;
    let global_token = api.token(global_reader).await;

    let (status, created) = api
        .post(
            &global_token,
            "/internal/pins/create",
            json!({ "associated_id": project, "pin_type": "project" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{created}");

    let (status, not_found) = api
        .post(
            &global_token,
            "/internal/pins/create",
            json!({ "associated_id": missing, "pin_type": "project" }),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{not_found}");
    assert_eq!(not_found["error"], "project-not-found");
}

#[actix_web::test]
async fn listing_pins_hides_projects_the_user_lost_access_to() {
    let api = Api::new().await;
    let project_a = api.app.project().await;
    let project_b = api.app.project().await;

    let user = api.app.user().await;
    api.app.collaborator(project_a, user).await;
    // Duplicate grants must not duplicate the pin row in the listing.
    api.app.grant(user, "projects:read", Some(project_b)).await;
    api.app.grant(user, "projects:read", Some(project_b)).await;
    let token = api.token(user).await;

    for project in [project_a, project_b] {
        let (status, body) = api
            .post(
                &token,
                "/internal/pins/create",
                json!({ "associated_id": project, "pin_type": "project" }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    let uri = "/internal/pins?pin_type=project&columns=pin_id,pin_associated_id,pin_order_key";

    let (status, body) = api.get(&token, uri).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(pin_ids(&body), vec![project_a.to_string(), project_b.to_string()]);

    Delete::new("project_associations", &api.app.state)
        .filter(col("project_association_project_id").eq(project_a))
        .filter(col("project_association_associated_id").eq(user))
        .filter(col("project_association_type").eq("user"))
        .execute()
        .await
        .expect("remove collaborator");

    let (status, body) = api.get(&token, uri).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(pin_ids(&body), vec![project_b.to_string()]);

    Delete::new("user_permissions", &api.app.state)
        .filter(col("user_id").eq(user))
        .filter(col("resource_id").eq(project_b))
        .execute()
        .await
        .expect("revoke scoped projects:read");

    let (status, body) = api.get(&token, uri).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(pin_ids(&body).is_empty(), "{body}");

    api.app.grant(user, "projects:read", None).await;
    let (status, body) = api.get(&token, uri).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(pin_ids(&body), vec![project_a.to_string(), project_b.to_string()]);

    let (status, _) = api
        .get(&token, "/internal/pins?pin_type=task&columns=pin_id")
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

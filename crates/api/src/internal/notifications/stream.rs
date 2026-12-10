// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{get, web, Error, HttpRequest, HttpResponse, ResponseError};
use actix_ws::Message;
use futures_util::StreamExt;
use serde::Deserialize;
use tokio::sync::broadcast::error::RecvError;

use crate::web_auth::get_user_id_from_token;
use laterite_core::AppState;

#[derive(Deserialize)]
struct StreamQuery {
    token: String,
}

#[get("/stream")]
pub async fn notifications_websocket(
    state: web::Data<AppState>,
    request: HttpRequest,
    query: web::Query<StreamQuery>,
    body: web::Payload,
) -> Result<HttpResponse, Error> {
    let user_id = match get_user_id_from_token(&state, &query.token) {
        Ok(user_id) => user_id,
        Err(e) => return Ok(e.error_response()),
    };

    let (response, mut session, mut messages) = actix_ws::handle(&request, body)?;
    let mut notification_events = state.notification_events.subscribe();

    actix_web::rt::spawn(async move {
        loop {
            tokio::select! {
                message = messages.next() => {
                    let Some(message) = message else {
                        break;
                    };

                    match message {
                        Ok(Message::Ping(data)) => {
                            if session.pong(&data).await.is_err() {
                                break;
                            }
                        }
                        Ok(Message::Close(reason)) => {
                            let _ = session.close(reason).await;
                            break;
                        }
                        Ok(_) => {}
                        Err(error) => {
                            log::warn!("WebSocket error: {error}");
                            break;
                        }
                    }
                }
                event = notification_events.recv() => match event {
                    Ok(event) if event.user_id == user_id => {
                        if session.text(event.notification.to_string()).await.is_err() {
                            break;
                        }
                    }
                    Ok(_) => {}
                    Err(RecvError::Lagged(_)) => {
                        if session.text(r#"{"type":"sync"}"#).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }
        }
    });

    Ok(response)
}

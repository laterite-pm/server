// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! laterite-core
//!
//! Framework-agnostic business logic shared by the web server and the CLI.
//! Domain entities (`tasks`, `projects`, `files`, …) live under [`entities`];
//! shared infrastructure (`database`, `config`, `utils`, `queue`, [`state`], …)
//! sits at the crate root.
//!
//! # `AppState` — the shared handle
//!
//! [`AppState`] bundles everything a request/command needs: the DB pool, auth
//! keys, and parsed config. It is the single value both entry points build and
//! hand to the core functions.
//!
//! **Design rule:** core functions should borrow it — `fn do_thing(state: &AppState, …)`
//! — never `actix_web::web::Data<AppState>`. That keeps them callable from the
//! CLI (which has no actix) and the web server alike. For work that outlives the
//! caller (background/queue tasks), pass an owned [`std::sync::Arc<AppState>`].
//!
//! ## Web server (actix-web)
//!
//! Wrap the state in actix's `Data` (an `Arc` under the hood). Handlers receive
//! `web::Data<AppState>`; `&data` deref-coerces to `&AppState` at the call, so
//! the shared core functions just work. Spawned workers take an owned `Arc` via
//! `into_inner()`.
//!
//! ```ignore
//! let app_data = web::Data::new(AppState { /* … */ });
//!
//! // hand an owned Arc to a background worker
//! laterite_core::queue::spawn(app_data.clone().into_inner());
//!
//! // inside a handler:
//! async fn handler(app_data: web::Data<AppState>) -> HttpResponse {
//!     let users = list_users(&app_data /* &AppState via Deref */).await?;
//!     // …
//! }
//! ```
//!
//! ## CLI
//!
//! Build the same struct directly and pass `&state` to the same functions — no
//! web framework involved. Wrap in `Arc` only if you spawn concurrent tasks.
//!
//! ```ignore
//! let config = laterite_core::config::get::get_config(args.dev)?;
//! let db = &config.database;
//! let state = AppState {
//!     auth_keys: laterite_core::database::token::init_auth_keys(&config.auth.key_file).await?,
//!     db_pool: laterite_core::database::connect::connect(
//!         &db.host, db.port, &db.username, &db.password, &db.database,
//!     ).await?,
//!     config: config.clone(),
//! };
//!
//! let users = list_users(&state).await?; // same core fn the web server calls
//! ```

pub mod actor;
pub mod auth;
pub mod config;
pub mod database;
pub mod editor;
pub mod entities;
pub mod export;
pub mod import;
pub mod logger;
pub mod mail;
pub mod permissions;
pub mod queue;
pub mod request;
pub mod risk;
pub mod runner;
pub mod state;
pub mod storage;
pub mod utils;

pub use state::AppState;

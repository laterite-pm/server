// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_cors::Cors;
use actix_web::{middleware::Logger, web, App, HttpServer};
use log::{info, warn};

use laterite_core::auth::init_auth_keys;
use laterite_core::config::get::get_config;
use laterite_core::database::connect::connect;
use laterite_core::entities::settings::ensure_project_creator_role;
use laterite_core::{queue, runner, AppState};

pub mod error;
mod internal;
mod public;
mod sso;
pub mod upload;
pub mod web_auth;

pub use internal::internal_api_router;
pub use public::public_api_router;

/// Build application state and run the HTTP server.
///
/// `dev` selects the local `config.toml` over the system config. Blocks until
/// the server stops. All actix runtime setup is encapsulated here.
#[actix_web::main]
pub async fn run(dev: bool) -> std::io::Result<()> {
    // std::env::set_var("RUST_BACKTRACE", "1");

    let config = get_config(dev).unwrap();

    if log::set_logger(Box::leak(Box::new(laterite_core::logger::FileLogger::new(
        &config.log,
    ))))
    .is_ok()
    {
        log::set_max_level(log::LevelFilter::Info);
    }

    let db = &config.database;

    let auth_keys = match init_auth_keys(&config.auth.key_file).await {
        Ok(v) => v,
        Err(e) => {
            eprintln!("Unable to initialize authentication keys: {}", e);
            return Err(std::io::Error::other("Auth key initialization failed"));
        }
    };

    let (notification_events, _) = tokio::sync::broadcast::channel(256);

    let mailer = match laterite_core::mail::connect(&config.mail).await {
        Ok(v) => v,
        Err(e) => {
            eprintln!("Unable to initialize mailer: {}", e);
            return Err(std::io::Error::other("Mailer initialization failed"));
        }
    };

    let storage = match laterite_core::storage::Storage::from_config(&config.storage) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("Unable to initialize storage: {}", e);
            return Err(std::io::Error::other("Storage initialization failed"));
        }
    };

    let state = AppState {
        auth_keys,
        db_pool: connect(&db.host, db.port, &db.username, &db.password, &db.database)
            .await
            .unwrap(),
        config: config.clone(),
        notification_events,
        mailer,
        storage,
    };

    if let Err(e) = ensure_project_creator_role(&state).await {
        warn!("Unable to seed the project creator role: {}", e);
    }

    let app_data = actix_web::web::Data::new(state);

    info!(
        "Starting server for database {} on port {}",
        db.database, config.server.port
    );

    queue::spawn(app_data.clone().into_inner());
    runner::spawn(app_data.clone().into_inner());

    let allowed_origins = config.server.allowed_origins.clone();

    HttpServer::new(move || {
        let logger = Logger::default().log_target("access");

        let mut cors = Cors::default();
        for origin in &allowed_origins {
            cors = cors.allowed_origin(origin);
        }

        cors = cors
            .allowed_methods(vec!["GET", "POST", "PUT", "DELETE", "PATCH", "OPTIONS"])
            .allowed_headers(vec![
                actix_web::http::header::AUTHORIZATION,
                actix_web::http::header::ACCEPT,
                actix_web::http::header::CONTENT_TYPE,
            ])
            .supports_credentials()
            .max_age(3600);

        App::new()
            .app_data(app_data.clone())
            .wrap(logger)
            .wrap(cors)
            .service(
                web::scope("/api")
                    .service(internal_api_router())
                    .service(public_api_router())
                    .service(sso::sso_router()),
            )
    })
    .bind(("0.0.0.0", config.server.port))?
    .run()
    .await
}

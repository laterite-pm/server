// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Support for tests that need a database: an [`AppState`] on a PostgreSQL
//! database of its own, which is dropped again when the test ends.
//!
//! The server is the one from `docker compose up postgres`, unless the
//! `LATERITE_TEST_DB_HOST`, `_PORT`, `_USER` and `_PASSWORD` variables say
//! otherwise.

mod fixtures;
mod sessions;

pub use sessions::{error_code, CLIENT_IP};

use std::{
    collections::hash_map::DefaultHasher,
    env,
    hash::{Hash, Hasher},
    path::PathBuf,
    time::Duration,
};

use alphadb::{
    prelude::{AlphaDB, Get, ToleratedVerificationIssueLevel},
    version_source::build_version_source_from_dir,
};
use laterite_core::{
    auth::init_auth_keys,
    config::Config,
    database::{connect::connect, query::Insert},
    storage::Storage,
    AppState,
};
use sqlx::{postgres::PgConnectOptions, ConnectOptions, Connection, PgConnection};
use tokio::sync::OnceCell;
use uuid::Uuid;

const DATABASE_PREFIX: &str = "laterite_test_";

// Arbitrary, only has to be the same in every test process.
const TEMPLATE_LOCK: i64 = 7_365_100;

static TEMPLATE: OnceCell<String> = OnceCell::const_new();

#[derive(Clone)]
struct Server {
    host: String,
    port: u16,
    username: String,
    password: String,
}

impl Server {
    fn from_env() -> Self {
        let variable = |name: &str, default: &str| {
            env::var(format!("LATERITE_TEST_DB_{name}")).unwrap_or_else(|_| default.to_string())
        };

        Server {
            host: variable("HOST", "localhost"),
            port: variable("PORT", "54")
                .parse()
                .expect("LATERITE_TEST_DB_PORT is not a port number"),
            username: variable("USER", "postgres"),
            password: variable("PASSWORD", "test"),
        }
    }

    /// A connection for creating and dropping databases.
    async fn admin(&self) -> PgConnection {
        let options = PgConnectOptions::new()
            .host(&self.host)
            .port(self.port)
            .username(&self.username)
            .password(&self.password)
            .database("postgres");

        match options.connect().await {
            Ok(connection) => connection,
            Err(e) => panic!(
                "Could not connect to PostgreSQL at {}:{} ({e}). Start it with \
                 `docker compose up postgres`, or point LATERITE_TEST_DB_HOST, _PORT, \
                 _USER and _PASSWORD at another server.",
                self.host, self.port
            ),
        }
    }
}

/// An [`AppState`] on a database of its own, holding the current structure
/// from `db/` and no rows.
pub struct TestApp {
    pub state: AppState,
    server: Server,
    database: String,
    directory: PathBuf,
}

impl TestApp {
    pub async fn new() -> TestApp {
        let server = Server::from_env();
        let template = TEMPLATE.get_or_init(|| build_template(&server)).await;
        let database = format!("{DATABASE_PREFIX}{}", Uuid::new_v4().simple());

        create_from_template(&server, &database, template).await;

        let directory = env::temp_dir().join(&database);

        let mut config = Config::default();
        config.database.host = server.host.clone();
        config.database.port = server.port;
        config.database.username = server.username.clone();
        config.database.password = server.password.clone();
        config.database.database = database.clone();
        config.storage.location = directory.join("storage");
        config.auth.key_file = directory.join("auth_keys.der");

        let storage = Storage::from_config(&config.storage).expect("storage in a temp directory");
        let auth_keys = init_auth_keys(&config.auth.key_file)
            .await
            .expect("auth keys in a temp directory");
        let db_pool = connect(
            &server.host,
            server.port,
            &server.username,
            &server.password,
            &database,
        )
        .await
        .expect("a pool on the test database");
        let (notification_events, _) = tokio::sync::broadcast::channel(16);

        TestApp {
            state: AppState {
                auth_keys,
                db_pool,
                config,
                notification_events,
                mailer: None,
                storage,
            },
            server,
            database,
            directory,
        }
    }

    /// A new user without a password. Returns its id.
    pub async fn user(&self) -> Uuid {
        let (user_id,) = Insert::new("users", &self.state)
            .set("email", format!("{}@example.test", Uuid::new_v4().simple()))
            .set("first_name", "Test".to_string())
            .set("last_name", "User".to_string())
            .entity_column("user_id")
            .returning("user_id")
            .fetch_one::<(Uuid,)>()
            .await
            .expect("a user row");

        user_id
    }

    /// A project with nothing else on it. Returns its id.
    pub async fn project(&self) -> Uuid {
        let (project_id,) = Insert::new("projects", &self.state)
            .set("project_name", "Project")
            .entity_column("project_id")
            .returning("project_id")
            .fetch_one::<(Uuid,)>()
            .await
            .expect("a project row");

        project_id
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        let server = self.server.clone();
        let database = self.database.clone();

        // Drop can't await, and the test's own runtime may be shutting down.
        // A database that is left behind is removed by a later test run.
        let _ = std::thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };

            runtime.block_on(async {
                let mut admin = server.admin().await;
                let _ = sqlx::query(&format!(
                    "DROP DATABASE IF EXISTS \"{database}\" WITH (FORCE)"
                ))
                .execute(&mut admin)
                .await;
            });
        })
        .join();

        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

async fn create_from_template(server: &Server, database: &str, template: &str) {
    let mut admin = server.admin().await;
    let create = format!("CREATE DATABASE \"{database}\" TEMPLATE \"{template}\"");

    // PostgreSQL refuses to copy a template another session is connected to,
    // which is briefly the case right after the template was built.
    for attempt in 0.. {
        match sqlx::query(&create).execute(&mut admin).await {
            Ok(_) => return,
            Err(e) if attempt < 20 && e.to_string().contains("being accessed by other users") => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(e) => panic!("Could not create test database {database}: {e}"),
        }
    }
}

/// Returns the name of a database holding the structure from `db/`, building
/// it when no earlier test run left one for these version files.
async fn build_template(server: &Server) -> String {
    let source_dir = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../db"));
    let version_source = match build_version_source_from_dir(&source_dir) {
        Ok(version_source) => version_source.to_string(),
        Err(e) => panic!("Invalid version source in db/: {}", e.message()),
    };

    let mut hasher = DefaultHasher::new();
    version_source.hash(&mut hasher);
    let template = format!("{DATABASE_PREFIX}template_{:016x}", hasher.finish());
    let building = format!("{template}_building");

    let mut admin = server.admin().await;

    // Test binaries can run side by side; only one of them builds the template.
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(TEMPLATE_LOCK)
        .execute(&mut admin)
        .await
        .expect("the template lock");

    // Databases of test runs that were killed, and templates of older version
    // files. A database a running test still uses has connections.
    let leftovers: Vec<(String,)> = sqlx::query_as(
        "SELECT datname FROM pg_database d \
         WHERE datname LIKE $1 AND datname <> $2 \
         AND NOT EXISTS (SELECT 1 FROM pg_stat_activity a WHERE a.datname = d.datname)",
    )
    .bind(format!("{}%", DATABASE_PREFIX.replace('_', "\\_")))
    .bind(&template)
    .fetch_all(&mut admin)
    .await
    .expect("the list of test databases");

    for (leftover,) in leftovers {
        let _ = sqlx::query(&format!("DROP DATABASE IF EXISTS \"{leftover}\""))
            .execute(&mut admin)
            .await;
    }

    let (exists,): (bool,) =
        sqlx::query_as("SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1)")
            .bind(&template)
            .fetch_one(&mut admin)
            .await
            .expect("the template lookup");

    if !exists {
        sqlx::query(&format!("CREATE DATABASE \"{building}\""))
            .execute(&mut admin)
            .await
            .expect("an empty template database");

        let migration = {
            let server = server.clone();
            let building = building.clone();

            // AlphaDB uses a blocking client, which can't run on an async worker thread.
            tokio::task::spawn_blocking(move || {
                let mut alphadb = AlphaDB::new(alphadb::engine::postgres());

                alphadb.connect(
                    &server.host,
                    &server.username,
                    &server.password,
                    &building,
                    server.port,
                )?;
                alphadb.init()?;
                alphadb.update(version_source, None, ToleratedVerificationIssueLevel::Low)
            })
            .await
            .expect("the migration task")
        };

        if let Err(e) = migration {
            panic!("Could not apply the version files in db/: {}", e.message());
        }

        // Renamed last, so a half-built template is never picked up.
        sqlx::query(&format!(
            "ALTER DATABASE \"{building}\" RENAME TO \"{template}\""
        ))
        .execute(&mut admin)
        .await
        .expect("the finished template");
    }

    let _ = admin.close().await;

    template
}

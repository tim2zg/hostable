use rand::distr::{Alphanumeric, SampleString};
use sqlx::postgres::PgPoolOptions;
use sqlx::sqlite::SqlitePoolOptions;
use sqlx::{Pool, Postgres, Sqlite};
use std::fs;
use std::path::Path;

#[derive(Clone)]
pub enum DbBackend {
    Postgres(Pool<Postgres>),
    Sqlite(Pool<Sqlite>),
}

impl DbBackend {
    pub async fn migrate_metadata(&self) -> Result<(), String> {
        let statements = [
            "CREATE TABLE IF NOT EXISTS hostable_schema_migrations (version INTEGER PRIMARY KEY)",
            "CREATE TABLE IF NOT EXISTS hostable_records (kind VARCHAR(32) NOT NULL, id VARCHAR(128) NOT NULL, body TEXT NOT NULL, PRIMARY KEY (kind, id))",
            "INSERT INTO hostable_schema_migrations (version) VALUES (1) ON CONFLICT (version) DO NOTHING",
        ];
        match self {
            Self::Postgres(pool) => {
                let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
                for sql in statements {
                    sqlx::query(sql)
                        .execute(&mut *tx)
                        .await
                        .map_err(|e| e.to_string())?;
                }
                tx.commit().await.map_err(|e| e.to_string())
            }
            Self::Sqlite(pool) => {
                let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
                for sql in statements {
                    sqlx::query(sql)
                        .execute(&mut *tx)
                        .await
                        .map_err(|e| e.to_string())?;
                }
                tx.commit().await.map_err(|e| e.to_string())
            }
        }
    }

    pub async fn put_record(
        &self,
        kind: &str,
        id: &str,
        body: &serde_json::Value,
    ) -> Result<(), String> {
        let body = body.to_string();
        match self {
            Self::Postgres(pool) => {
                sqlx::query("INSERT INTO hostable_records (kind,id,body) VALUES ($1,$2,$3) ON CONFLICT (kind,id) DO UPDATE SET body=EXCLUDED.body").bind(kind).bind(id).bind(body).execute(pool).await.map_err(|e| e.to_string())?;
            }
            Self::Sqlite(pool) => {
                sqlx::query("INSERT INTO hostable_records (kind,id,body) VALUES (?,?,?) ON CONFLICT (kind,id) DO UPDATE SET body=excluded.body").bind(kind).bind(id).bind(body).execute(pool).await.map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub async fn put_records(
        &self,
        records: &[(&str, &str, &serde_json::Value)],
    ) -> Result<(), String> {
        match self {
            Self::Postgres(pool) => {
                let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
                for (kind, id, value) in records {
                    sqlx::query("INSERT INTO hostable_records (kind,id,body) VALUES ($1,$2,$3) ON CONFLICT (kind,id) DO UPDATE SET body=EXCLUDED.body")
                        .bind(*kind)
                        .bind(*id)
                        .bind(value.to_string())
                        .execute(&mut *tx)
                        .await
                        .map_err(|e| e.to_string())?;
                }
                tx.commit().await.map_err(|e| e.to_string())
            }
            Self::Sqlite(pool) => {
                let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
                for (kind, id, value) in records {
                    sqlx::query("INSERT INTO hostable_records (kind,id,body) VALUES (?,?,?) ON CONFLICT (kind,id) DO UPDATE SET body=excluded.body")
                        .bind(*kind)
                        .bind(*id)
                        .bind(value.to_string())
                        .execute(&mut *tx)
                        .await
                        .map_err(|e| e.to_string())?;
                }
                tx.commit().await.map_err(|e| e.to_string())
            }
        }
    }

    pub async fn get_record(
        &self,
        kind: &str,
        id: &str,
    ) -> Result<Option<serde_json::Value>, String> {
        let row: Option<(String,)> = match self {
            Self::Postgres(pool) => {
                sqlx::query_as("SELECT body FROM hostable_records WHERE kind=$1 AND id=$2")
                    .bind(kind)
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(|e| e.to_string())?
            }
            Self::Sqlite(pool) => {
                sqlx::query_as("SELECT body FROM hostable_records WHERE kind=? AND id=?")
                    .bind(kind)
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(|e| e.to_string())?
            }
        };
        row.map(|(body,)| serde_json::from_str(&body).map_err(|e| e.to_string()))
            .transpose()
    }

    pub async fn list_records(&self, kind: &str) -> Result<Vec<serde_json::Value>, String> {
        let rows: Vec<(String,)> = match self {
            Self::Postgres(pool) => {
                sqlx::query_as("SELECT body FROM hostable_records WHERE kind=$1 ORDER BY id")
                    .bind(kind)
                    .fetch_all(pool)
                    .await
                    .map_err(|e| e.to_string())?
            }
            Self::Sqlite(pool) => {
                sqlx::query_as("SELECT body FROM hostable_records WHERE kind=? ORDER BY id")
                    .bind(kind)
                    .fetch_all(pool)
                    .await
                    .map_err(|e| e.to_string())?
            }
        };
        rows.into_iter()
            .map(|(body,)| serde_json::from_str(&body).map_err(|e| e.to_string()))
            .collect()
    }

    pub async fn delete_record(&self, kind: &str, id: &str) -> Result<(), String> {
        match self {
            Self::Postgres(pool) => {
                sqlx::query("DELETE FROM hostable_records WHERE kind=$1 AND id=$2")
                    .bind(kind)
                    .bind(id)
                    .execute(pool)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            Self::Sqlite(pool) => {
                sqlx::query("DELETE FROM hostable_records WHERE kind=? AND id=?")
                    .bind(kind)
                    .bind(id)
                    .execute(pool)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub async fn init(database_url: Option<String>) -> Result<(Self, String), String> {
        let (db_url, is_postgres) = match database_url {
            Some(url) if url.starts_with("postgres://") || url.starts_with("postgresql://") => {
                (url, true)
            }
            Some(url) if url.starts_with("sqlite:") => (url, false),
            Some(url) if !url.trim().is_empty() => (format!("sqlite://{}?mode=rwc", url), false),
            _ => {
                let default_path = if Path::new("/etc/hostable").is_dir() {
                    "/etc/hostable/hostable.db"
                } else {
                    "./hostable.db"
                };
                (format!("sqlite://{}?mode=rwc", default_path), false)
            }
        };

        if is_postgres {
            tracing::info!("Initializing PostgreSQL metadata database");
            let pool = PgPoolOptions::new()
                .max_connections(5)
                .connect(&db_url)
                .await
                .map_err(|e| format!("Failed to connect to PostgreSQL: {}", e))?;

            sqlx::query(
                r#"
                CREATE TABLE IF NOT EXISTS users (
                    id SERIAL PRIMARY KEY,
                    username VARCHAR(255) NOT NULL UNIQUE,
                    api_token VARCHAR(255) NOT NULL UNIQUE,
                    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
                )
                "#,
            )
            .execute(&pool)
            .await
            .map_err(|e| format!("Failed to initialize PostgreSQL schema: {}", e))?;

            let admin_token = Self::ensure_admin_token_pg(&pool).await?;
            Ok((DbBackend::Postgres(pool), admin_token))
        } else {
            tracing::info!("Initializing Embedded SQLite database ({})", db_url);
            #[cfg(unix)]
            let mut sqlite_path = None;
            if let Some(path_str) = db_url.strip_prefix("sqlite://") {
                let clean_path = path_str.split('?').next().unwrap_or(path_str);
                if let Some(parent) = Path::new(clean_path).parent() {
                    if !parent.as_os_str().is_empty() && !parent.exists() {
                        let _ = fs::create_dir_all(parent);
                    }
                }
                #[cfg(unix)]
                {
                    sqlite_path = Some(clean_path.to_string());
                }
            }

            let pool = SqlitePoolOptions::new()
                .max_connections(5)
                .connect(&db_url)
                .await
                .map_err(|e| format!("Failed to connect to SQLite: {}", e))?;

            // The metadata database contains the token verifier and all platform
            // records. Protect it even when the process runs outside systemd's
            // UMask=0077 or a hardened container runtime.
            #[cfg(unix)]
            if let Some(path) = &sqlite_path {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(path, fs::Permissions::from_mode(0o600))
                    .map_err(|e| format!("Failed to secure SQLite database: {}", e))?;
            }

            sqlx::query(
                r#"
                CREATE TABLE IF NOT EXISTS users (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    username TEXT NOT NULL UNIQUE,
                    api_token TEXT NOT NULL UNIQUE,
                    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
                )
                "#,
            )
            .execute(&pool)
            .await
            .map_err(|e| format!("Failed to initialize SQLite schema: {}", e))?;

            let admin_token = Self::ensure_admin_token_sqlite(&pool).await?;
            Ok((DbBackend::Sqlite(pool), admin_token))
        }
    }

    pub fn hash_token(token: &str) -> String {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(token.as_bytes());
        hex::encode(hasher.finalize())
    }

    async fn ensure_admin_token_pg(pool: &Pool<Postgres>) -> Result<String, String> {
        let existing: Option<(String,)> =
            sqlx::query_as("SELECT api_token FROM users WHERE username = 'admin'")
                .fetch_optional(pool)
                .await
                .map_err(|e| e.to_string())?;

        if let Some((stored,)) = existing {
            // If stored token is in plaintext legacy format (starts with hst_), migrate to hash
            if stored.starts_with("hst_") {
                let hashed = Self::hash_token(&stored);
                let _ = sqlx::query("UPDATE users SET api_token = $1 WHERE username = 'admin'")
                    .bind(&hashed)
                    .execute(pool)
                    .await;
                return Ok(stored);
            }
            return Ok("[hashed token configured in database]".to_string());
        }

        let raw_token = format!("hst_{}", Alphanumeric.sample_string(&mut rand::rng(), 32));
        let hashed_token = Self::hash_token(&raw_token);
        sqlx::query("INSERT INTO users (username, api_token) VALUES ($1, $2)")
            .bind("admin")
            .bind(&hashed_token)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;

        Ok(raw_token)
    }

    async fn ensure_admin_token_sqlite(pool: &Pool<Sqlite>) -> Result<String, String> {
        let existing: Option<(String,)> =
            sqlx::query_as("SELECT api_token FROM users WHERE username = 'admin'")
                .fetch_optional(pool)
                .await
                .map_err(|e| e.to_string())?;

        if let Some((stored,)) = existing {
            if stored.starts_with("hst_") {
                let hashed = Self::hash_token(&stored);
                let _ = sqlx::query("UPDATE users SET api_token = ? WHERE username = 'admin'")
                    .bind(&hashed)
                    .execute(pool)
                    .await;
                return Ok(stored);
            }
            return Ok("[hashed token configured in database]".to_string());
        }

        let raw_token = format!("hst_{}", Alphanumeric.sample_string(&mut rand::rng(), 32));
        let hashed_token = Self::hash_token(&raw_token);
        sqlx::query("INSERT INTO users (username, api_token) VALUES (?, ?)")
            .bind("admin")
            .bind(&hashed_token)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;

        Ok(raw_token)
    }

    fn looks_like_token_hash(value: &str) -> bool {
        value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
    }

    pub async fn verify_token(&self, raw_token: &str) -> Result<bool, String> {
        if raw_token.is_empty() {
            return Ok(false);
        }
        let hashed = Self::hash_token(raw_token);
        // Accepting the stored value itself would turn a database read into an
        // admin login. Only exact hash matches are valid for current tokens; the
        // plaintext branch exists solely to migrate pre-hash installations.
        let legacy_candidate = !Self::looks_like_token_hash(raw_token);
        match self {
            DbBackend::Postgres(pool) => {
                let current: Option<(i32,)> =
                    sqlx::query_as("SELECT id FROM users WHERE api_token = $1")
                        .bind(&hashed)
                        .fetch_optional(pool)
                        .await
                        .map_err(|e| e.to_string())?;
                if current.is_some() {
                    return Ok(true);
                }
                if !legacy_candidate {
                    return Ok(false);
                }
                let legacy: Option<(i32, String)> =
                    sqlx::query_as("SELECT id, api_token FROM users WHERE api_token = $1")
                        .bind(raw_token)
                        .fetch_optional(pool)
                        .await
                        .map_err(|e| e.to_string())?;
                if let Some((id, stored)) = legacy {
                    if Self::looks_like_token_hash(&stored) {
                        return Ok(false);
                    }
                    let _ = sqlx::query("UPDATE users SET api_token = $1 WHERE id = $2")
                        .bind(&hashed)
                        .bind(id)
                        .execute(pool)
                        .await;
                    Ok(true)
                } else {
                    Ok(false)
                }
            }
            DbBackend::Sqlite(pool) => {
                let current: Option<(i64,)> =
                    sqlx::query_as("SELECT id FROM users WHERE api_token = ?")
                        .bind(&hashed)
                        .fetch_optional(pool)
                        .await
                        .map_err(|e| e.to_string())?;
                if current.is_some() {
                    return Ok(true);
                }
                if !legacy_candidate {
                    return Ok(false);
                }
                let legacy: Option<(i64, String)> =
                    sqlx::query_as("SELECT id, api_token FROM users WHERE api_token = ?")
                        .bind(raw_token)
                        .fetch_optional(pool)
                        .await
                        .map_err(|e| e.to_string())?;
                if let Some((id, stored)) = legacy {
                    if Self::looks_like_token_hash(&stored) {
                        return Ok(false);
                    }
                    let _ = sqlx::query("UPDATE users SET api_token = ? WHERE id = ?")
                        .bind(&hashed)
                        .bind(id)
                        .execute(pool)
                        .await;
                    Ok(true)
                } else {
                    Ok(false)
                }
            }
        }
    }

    pub async fn reset_admin_token(&self) -> Result<String, String> {
        let raw = format!("hst_{}", Alphanumeric.sample_string(&mut rand::rng(), 64));
        let hash = Self::hash_token(&raw);
        match self {
            Self::Postgres(pool) => {
                sqlx::query("UPDATE users SET api_token=$1 WHERE username='admin'")
                    .bind(&hash)
                    .execute(pool)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            Self::Sqlite(pool) => {
                sqlx::query("UPDATE users SET api_token=? WHERE username='admin'")
                    .bind(&hash)
                    .execute(pool)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(raw)
    }

    pub fn engine_name(&self) -> &'static str {
        match self {
            DbBackend::Postgres(_) => "PostgreSQL",
            DbBackend::Sqlite(_) => "Embedded SQLite",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_sqlite_init_and_verify() {
        let temp_dir = std::env::temp_dir();
        let db_path = temp_dir.join(format!("test_hostable_{}.db", rand::random::<u32>()));
        let db_url = format!("sqlite://{}?mode=rwc", db_path.display());

        let (backend, token) = DbBackend::init(Some(db_url))
            .await
            .expect("SQLite init failed");
        assert_eq!(backend.engine_name(), "Embedded SQLite");
        assert!(token.starts_with("hst_"));

        // Verify the token stored in database is hashed, NOT plaintext
        if let DbBackend::Sqlite(pool) = &backend {
            let (stored_token,): (String,) =
                sqlx::query_as("SELECT api_token FROM users WHERE username = 'admin'")
                    .fetch_one(pool)
                    .await
                    .expect("fetch stored token failed");
            assert_ne!(stored_token, token, "Stored token must not be plaintext");
            assert_eq!(
                stored_token,
                DbBackend::hash_token(&token),
                "Stored token must match SHA-256 hash"
            );
        }

        let valid = backend.verify_token(&token).await.expect("verify failed");
        assert!(valid);

        let invalid = backend
            .verify_token("wrong_token")
            .await
            .expect("verify failed");
        assert!(!invalid);

        let _ = std::fs::remove_file(db_path);
    }

    #[tokio::test]
    async fn test_legacy_token_migration() {
        let temp_dir = std::env::temp_dir();
        let db_path = temp_dir.join(format!("test_hostable_legacy_{}.db", rand::random::<u32>()));
        let db_url = format!("sqlite://{}?mode=rwc", db_path.display());

        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect(&db_url)
            .await
            .unwrap();

        sqlx::query(
            "CREATE TABLE users (id INTEGER PRIMARY KEY AUTOINCREMENT, username TEXT NOT NULL UNIQUE, api_token TEXT NOT NULL UNIQUE, created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP)",
        )
        .execute(&pool)
        .await
        .unwrap();

        let legacy_token = "hst_legacy_plaintext_token_123456";
        sqlx::query("INSERT INTO users (username, api_token) VALUES (?, ?)")
            .bind("legacy_user")
            .bind(legacy_token)
            .execute(&pool)
            .await
            .unwrap();

        let backend = DbBackend::Sqlite(pool.clone());

        // Verification must succeed with the legacy token
        let valid = backend
            .verify_token(legacy_token)
            .await
            .expect("verify legacy failed");
        assert!(valid);

        // Verification must have migrated the record in-place to SHA-256
        let (migrated_token,): (String,) =
            sqlx::query_as("SELECT api_token FROM users WHERE username = 'legacy_user'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(migrated_token, DbBackend::hash_token(legacy_token));

        let _ = std::fs::remove_file(db_path);
    }

    #[tokio::test]
    async fn stored_hash_is_not_accepted_as_a_bearer_token() {
        let db_path =
            std::env::temp_dir().join(format!("test_hostable_hash_{}.db", rand::random::<u32>()));
        let db_url = format!("sqlite://{}?mode=rwc", db_path.display());
        let (backend, token) = DbBackend::init(Some(db_url)).await.expect("init failed");
        assert!(backend.verify_token(&token).await.expect("verify failed"));
        let stored = match &backend {
            DbBackend::Sqlite(pool) => {
                let (value,): (String,) =
                    sqlx::query_as("SELECT api_token FROM users WHERE username = 'admin'")
                        .fetch_one(pool)
                        .await
                        .expect("fetch stored token failed");
                value
            }
            _ => unreachable!(),
        };
        assert!(
            !backend.verify_token(&stored).await.expect("verify failed"),
            "the stored verifier itself must not authenticate"
        );
        let _ = std::fs::remove_file(db_path);
    }
}

#[cfg(test)]
mod rotation_tests {
    use super::*;
    #[tokio::test]
    async fn reset_revokes_old_token_and_preserves_metadata() {
        let (db, old) = DbBackend::init(Some("sqlite::memory:".into()))
            .await
            .unwrap();
        db.migrate_metadata().await.unwrap();
        db.put_record("container", "101", &serde_json::json!({"name":"existing"}))
            .await
            .unwrap();
        let new = db.reset_admin_token().await.unwrap();
        assert!(!db.verify_token(&old).await.unwrap());
        assert!(db.verify_token(&new).await.unwrap());
        assert_eq!(
            db.get_record("container", "101").await.unwrap().unwrap()["name"],
            "existing"
        );
    }
}

//! Indexed job summaries and append-only events; historical jobs stay on disk.
use crate::{
    db::DbBackend,
    jobs::{Job, TaskEvent},
};
fn pg(sql: &str) -> String {
    let mut n = 0;
    sql.chars()
        .map(|c| {
            if c == '?' {
                n += 1;
                format!("${n}")
            } else {
                c.to_string()
            }
        })
        .collect()
}
macro_rules! exec {
 ($db:expr,$sql:expr $(,$arg:expr)*) => { match $db {
  DbBackend::Postgres(p)=>sqlx::query(&pg($sql))$(.bind($arg))*.execute(p).await.map(|r|r.rows_affected()).map_err(|e|e.to_string()),
  DbBackend::Sqlite(p)=>sqlx::query($sql)$(.bind($arg))*.execute(p).await.map(|r|r.rows_affected()).map_err(|e|e.to_string()),
 }};
}
macro_rules! rows {
 ($db:expr,$sql:expr $(,$arg:expr)*) => { match $db {
  DbBackend::Postgres(p)=>sqlx::query_as::<_,(String,)>(&pg($sql))$(.bind($arg))*.fetch_all(p).await.map_err(|e|e.to_string()),
  DbBackend::Sqlite(p)=>sqlx::query_as::<_,(String,)>($sql)$(.bind($arg))*.fetch_all(p).await.map_err(|e|e.to_string()),
 }};
}
const UPSERT: &str = "INSERT INTO hostable_jobs (id,status,created_at,updated_at,body) VALUES (?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET status=excluded.status,updated_at=excluded.updated_at,body=excluded.body";
const EVENT: &str = "INSERT INTO hostable_job_events (job_id,sequence,body) VALUES (?,?,?) ON CONFLICT(job_id,sequence) DO NOTHING";
fn snapshot(job: &Job) -> String {
    let mut copy = job.clone();
    copy.events.clear();
    serde_json::to_string(&copy).expect("Job serialization")
}
impl DbBackend {
    pub async fn migrate_jobs(&self) -> Result<(), String> {
        for sql in [
            "CREATE TABLE IF NOT EXISTS hostable_jobs (id VARCHAR(128) PRIMARY KEY,status VARCHAR(32) NOT NULL,created_at BIGINT NOT NULL,updated_at BIGINT NOT NULL,body TEXT NOT NULL)",
            "CREATE INDEX IF NOT EXISTS hostable_jobs_time ON hostable_jobs(created_at DESC,id DESC)",
            "CREATE INDEX IF NOT EXISTS hostable_jobs_status ON hostable_jobs(status)",
            "CREATE TABLE IF NOT EXISTS hostable_job_events (job_id VARCHAR(128) NOT NULL,sequence BIGINT NOT NULL,body TEXT NOT NULL,PRIMARY KEY(job_id,sequence))",
            "CREATE TABLE IF NOT EXISTS hostable_deploy_requests (request_key VARCHAR(128) PRIMARY KEY,request_hash VARCHAR(64) NOT NULL,job_id VARCHAR(128) NOT NULL)",
        ] {
            exec!(self, sql)?;
        }
        loop {
            let batch = rows!(
                self,
                "SELECT body FROM hostable_records WHERE kind='job' ORDER BY id LIMIT 100"
            )?;
            if batch.is_empty() {
                break;
            }
            for (body,) in batch {
                let job: Job = match serde_json::from_str(&body) {
                    Ok(job) => job,
                    Err(e) => {
                        tracing::error!(
                            "Quarantining unreadable legacy job record instead of aborting startup: {}",
                            e
                        );
                        let key = DbBackend::hash_token(&body);
                        self.put_record(
                            "corrupt_job",
                            &key,
                            &serde_json::json!({"error": e.to_string(), "body": body}),
                        )
                        .await?;
                        exec!(
                            self,
                            "DELETE FROM hostable_records WHERE kind='job' AND body=?",
                            &body
                        )?;
                        continue;
                    }
                };
                if self.job(&job.id).await?.is_none() {
                    self.save_job(&job, None).await?;
                }
                for event in &job.events {
                    exec!(
                        self,
                        EVENT,
                        &job.id,
                        event.sequence as i64,
                        serde_json::to_string(event).map_err(|e| e.to_string())?
                    )?;
                }
                self.delete_record("job", &job.id).await?;
            }
        }
        Ok(())
    }
    pub async fn save_job(&self, job: &Job, event: Option<&TaskEvent>) -> Result<(), String> {
        macro_rules! save {
            ($pool:expr,$pg:expr) => {{
                let mut tx = $pool.begin().await.map_err(|e| e.to_string())?;
                let sql = if $pg { pg(UPSERT) } else { UPSERT.into() };
                sqlx::query(&sql)
                    .bind(&job.id)
                    .bind(&job.status)
                    .bind(job.created_at as i64)
                    .bind(job.updated_at as i64)
                    .bind(snapshot(job))
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| e.to_string())?;
                if let Some(e) = event {
                    let sql = if $pg { pg(EVENT) } else { EVENT.into() };
                    sqlx::query(&sql)
                        .bind(&job.id)
                        .bind(e.sequence as i64)
                        .bind(serde_json::to_string(e).map_err(|e| e.to_string())?)
                        .execute(&mut *tx)
                        .await
                        .map_err(|e| e.to_string())?;
                    let sql = if $pg {
                        pg("DELETE FROM hostable_job_events WHERE job_id=? AND sequence<=?")
                    } else {
                        "DELETE FROM hostable_job_events WHERE job_id=? AND sequence<=?".into()
                    };
                    sqlx::query(&sql)
                        .bind(&job.id)
                        .bind(job.sequence.saturating_sub(400) as i64)
                        .execute(&mut *tx)
                        .await
                        .map_err(|e| e.to_string())?;
                }
                tx.commit().await.map_err(|e| e.to_string())
            }};
        }
        match self {
            Self::Postgres(p) => save!(p, true),
            Self::Sqlite(p) => save!(p, false),
        }
    }
    pub async fn submit_job(
        &self,
        job: &Job,
        key: Option<&str>,
        hash: &str,
    ) -> Result<(String, bool), String> {
        macro_rules! submit {($pool:expr,$pg:expr)=>{{
   let mut tx=$pool.begin().await.map_err(|e|e.to_string())?;
   if let Some(key)=key {
    let sql=if $pg {pg("INSERT INTO hostable_deploy_requests (request_key,request_hash,job_id) VALUES (?,?,?) ON CONFLICT(request_key) DO NOTHING")} else {"INSERT INTO hostable_deploy_requests (request_key,request_hash,job_id) VALUES (?,?,?) ON CONFLICT(request_key) DO NOTHING".into()};
    let inserted=sqlx::query(&sql).bind(key).bind(hash).bind(&job.id).execute(&mut *tx).await.map_err(|e|e.to_string())?.rows_affected();
    if inserted==0 {
     let sql=if $pg {pg("SELECT request_hash,job_id FROM hostable_deploy_requests WHERE request_key=?")} else {"SELECT request_hash,job_id FROM hostable_deploy_requests WHERE request_key=?".into()};
     let (saved,id):(String,String)=sqlx::query_as(&sql).bind(key).fetch_one(&mut *tx).await.map_err(|e|e.to_string())?;
     if saved!=hash {return Err("Idempotency key was already used with different deployment parameters".into());}
     tx.commit().await.map_err(|e|e.to_string())?;
     return Ok((id,false));
    }
   }
   let sql=if $pg {pg(UPSERT)} else {UPSERT.into()};
   sqlx::query(&sql).bind(&job.id).bind(&job.status).bind(job.created_at as i64).bind(job.updated_at as i64).bind(snapshot(job)).execute(&mut *tx).await.map_err(|e|e.to_string())?;
   tx.commit().await.map_err(|e|e.to_string())?;
   Ok((job.id.clone(),true))
  }};}
        match self {
            Self::Postgres(p) => submit!(p, true),
            Self::Sqlite(p) => submit!(p, false),
        }
    }
    pub async fn job(&self, id: &str) -> Result<Option<Job>, String> {
        let Some((body,)) = rows!(self, "SELECT body FROM hostable_jobs WHERE id=?", id)?
            .into_iter()
            .next()
        else {
            return Ok(None);
        };
        let mut job: Job = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        job.events = rows!(
            self,
            "SELECT body FROM hostable_job_events WHERE job_id=? ORDER BY sequence",
            id
        )?
        .into_iter()
        .map(|(v,)| serde_json::from_str(&v).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
        Ok(Some(job))
    }
    pub async fn job_page(
        &self,
        limit: usize,
        offset: usize,
        status: Option<&str>,
    ) -> Result<Vec<Job>, String> {
        let rows = if let Some(status) = status {
            rows!(
                self,
                "SELECT body FROM hostable_jobs WHERE status=? ORDER BY created_at DESC,id DESC LIMIT ? OFFSET ?",
                status,
                limit as i64,
                offset as i64
            )?
        } else {
            rows!(
                self,
                "SELECT body FROM hostable_jobs ORDER BY created_at DESC,id DESC LIMIT ? OFFSET ?",
                limit as i64,
                offset as i64
            )?
        };
        rows.into_iter()
            .map(|(v,)| serde_json::from_str(&v).map_err(|e| e.to_string()))
            .collect()
    }
    pub async fn deploy_request(&self, key: &str) -> Result<Option<String>, String> {
        Ok(rows!(
            self,
            "SELECT job_id FROM hostable_deploy_requests WHERE request_key=?",
            key
        )?
        .into_iter()
        .next()
        .map(|(id,)| id))
    }
    pub async fn prune_jobs(&self, before: u64) -> Result<(), String> {
        macro_rules! prune {($pool:expr,$pg:expr)=>{{
            let mut tx=$pool.begin().await.map_err(|e|e.to_string())?;
            let sql=if $pg {pg("DELETE FROM hostable_jobs WHERE status='succeeded' AND updated_at<?")}else{"DELETE FROM hostable_jobs WHERE status='succeeded' AND updated_at<?".into()};
            sqlx::query(&sql).bind(before as i64).execute(&mut *tx).await.map_err(|e|e.to_string())?;
            sqlx::query("DELETE FROM hostable_job_events WHERE NOT EXISTS (SELECT 1 FROM hostable_jobs WHERE hostable_jobs.id=hostable_job_events.job_id)").execute(&mut *tx).await.map_err(|e|e.to_string())?;
            tx.commit().await.map_err(|e|e.to_string())
        }};}
        // Request tombstones survive retention; retrying cannot redeploy.
        match self {
            Self::Postgres(p) => prune!(p, true),
            Self::Sqlite(p) => prune!(p, false),
        }
    }
}

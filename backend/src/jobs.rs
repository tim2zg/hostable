use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc};
use tokio::sync::{RwLock, broadcast};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskEvent {
    pub task_id: String,
    pub sequence: u64,
    pub timestamp: String,
    pub level: String,
    pub step: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub kind: String,
    pub resource: String,
    pub status: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub events: Vec<TaskEvent>,
    pub sequence: u64,
    #[serde(default)]
    pub cancel_requested: bool,
    #[serde(default)]
    pub cancellable: bool,
}

pub struct JobEngine {
    db: Arc<crate::db::DbBackend>,
    jobs: RwLock<HashMap<String, Job>>,
    bus: broadcast::Sender<TaskEvent>,
    locks: tokio::sync::Mutex<HashMap<String, std::sync::Weak<tokio::sync::Semaphore>>>,
    maintenance: RwLock<bool>,
    submissions: tokio::sync::Mutex<()>,
    event_serial: tokio::sync::Mutex<()>,
}

impl JobEngine {
    pub async fn new(db: Arc<crate::db::DbBackend>) -> Result<Self, String> {
        let (bus, _) = broadcast::channel(500);
        db.migrate_jobs().await?;
        for status in ["queued", "running"] {
            loop {
                let page = db.job_page(100, 0, Some(status)).await?;
                if page.is_empty() {
                    break;
                }
                for summary in page {
                    let mut job = match db.job(&summary.id).await {
                        Ok(Some(job)) => job,
                        Ok(None) => summary.clone(),
                        Err(e) => {
                            tracing::error!(
                                "Cannot read events for queued job {}: {}; marking it interrupted without that history",
                                summary.id,
                                e
                            );
                            let mut fallback = summary.clone();
                            fallback.events.clear();
                            fallback
                        }
                    };
                    job.status = "interrupted".into();
                    job.updated_at = crate::runtime::now();
                    job.sequence += 1;
                    let event=TaskEvent {task_id:job.id.clone(),sequence:job.sequence,timestamp:job.updated_at.to_string(),level:"error".into(),step:"INTERRUPTED".into(),message:"Hostable restarted during this operation. Inspect the resource before retrying.".into()};
                    db.save_job(&job, Some(&event)).await?;
                }
            }
        }
        Ok(Self {
            db,
            jobs: RwLock::new(HashMap::new()),
            bus,
            locks: Default::default(),
            maintenance: RwLock::new(false),
            submissions: Default::default(),
            event_serial: Default::default(),
        })
    }

    pub async fn create(&self, kind: &str, resource: &str) -> Result<String, String> {
        self.create_submission(kind, resource, None, "")
            .await
            .map(|(id, _)| id)
    }

    pub async fn create_deployment(
        &self,
        resource: &str,
        key: Option<&str>,
        hash: &str,
    ) -> Result<(String, bool), String> {
        self.create_submission("deploy", resource, key, hash).await
    }

    async fn create_submission(
        &self,
        kind: &str,
        resource: &str,
        key: Option<&str>,
        hash: &str,
    ) -> Result<(String, bool), String> {
        let _submission = self.submissions.lock().await;
        let maintenance = self.maintenance.read().await;
        if *maintenance {
            return Err("Manager update in progress; new operations are paused".into());
        }
        let id = crate::runtime::id("task");
        let now = crate::runtime::now();
        let job = Job {
            id: id.clone(),
            kind: kind.into(),
            resource: resource.into(),
            status: "queued".into(),
            created_at: now,
            updated_at: now,
            events: vec![],
            sequence: 0,
            cancel_requested: false,
            cancellable: matches!(kind, "deploy" | "replace" | "shell_update" | "rollback"),
        };
        let result = self.db.submit_job(&job, key, hash).await?;
        if result.1 {
            self.jobs.write().await.insert(id, job);
        }
        Ok(result)
    }

    pub async fn begin_maintenance(&self) -> Result<(), String> {
        let mut gate = self.maintenance.write().await;
        if *gate {
            return Err("Manager update already in progress".into());
        }
        if self
            .jobs
            .read()
            .await
            .values()
            .any(|j| matches!(j.status.as_str(), "queued" | "running"))
        {
            return Err("Wait for active operations to finish before updating the manager".into());
        }
        *gate = true;
        Ok(())
    }

    pub async fn end_maintenance(&self) {
        *self.maintenance.write().await = false;
    }

    pub fn subscribe(&self) -> broadcast::Receiver<TaskEvent> {
        self.bus.subscribe()
    }
    pub async fn get_events(&self, id: &str) -> Result<Vec<TaskEvent>, String> {
        Ok(self
            .try_get(id)
            .await?
            .map(|j| j.events)
            .unwrap_or_default())
    }
    pub async fn try_get(&self, id: &str) -> Result<Option<Job>, String> {
        if let Some(job) = self.jobs.read().await.get(id).cloned() {
            return Ok(Some(job));
        }
        self.db.job(id).await
    }
    pub async fn get(&self, id: &str) -> Option<Job> {
        match self.try_get(id).await {
            Ok(job) => job,
            Err(e) => {
                tracing::error!("Cannot read job: {}", e);
                None
            }
        }
    }
    pub async fn list(&self) -> Result<Vec<Job>, String> {
        self.db.job_page(200, 0, None).await
    }
    pub async fn page(
        &self,
        limit: usize,
        offset: usize,
        status: Option<&str>,
    ) -> Result<Vec<Job>, String> {
        self.db.job_page(limit, offset, status).await
    }
    pub async fn prune_history(&self) -> Result<(), String> {
        let days = std::env::var("HOSTABLE_JOB_RETENTION_DAYS")
            .unwrap_or_else(|_| "90".into())
            .parse::<u64>()
            .map_err(|_| "Invalid job retention days")?;
        if days > 3650 {
            return Err("Job retention must be 0–3650 days".into());
        }
        if days > 0 {
            self.db
                .prune_jobs(crate::runtime::now().saturating_sub(days * 86400))
                .await?;
        }
        Ok(())
    }

    pub async fn event(
        &self,
        id: &str,
        level: &str,
        step: &str,
        message: &str,
    ) -> Result<(), String> {
        // Serialize event mutations, but never hold the jobs map lock across a
        // database round-trip: readers (check_cancel, job lists) must not queue
        // behind a slow SQLite writer.
        let _serial = self.event_serial.lock().await;
        let mut job = {
            let cached = self.jobs.read().await.get(id).cloned();
            match cached {
                Some(job) => job,
                None => self.db.job(id).await?.ok_or("Unknown job")?,
            }
        };
        job.sequence += 1;
        job.updated_at = crate::runtime::now();
        job.status = match step {
            "COMPLETE" => "succeeded",
            "FAILED" => "failed",
            "CANCELLED" => "cancelled",
            "INSPECT" | "CANCEL_REQUESTED" => &job.status,
            "INTERRUPTED" => "interrupted",
            "QUEUE" => "queued",
            _ => "running",
        }
        .into();
        let event = TaskEvent {
            task_id: id.into(),
            sequence: job.sequence,
            timestamp: job.updated_at.to_string(),
            level: level.into(),
            step: step.into(),
            message: message.chars().take(2000).collect(),
        };
        job.events.push(event.clone());
        if job.events.len() > 400 {
            job.events.remove(0);
        }
        self.db.save_job(&job, Some(&event)).await?;
        {
            let mut jobs = self.jobs.write().await;
            if matches!(job.status.as_str(), "running" | "queued") {
                jobs.insert(id.into(), job);
            } else {
                jobs.remove(id);
            }
        }
        let _ = self.bus.send(event);
        Ok(())
    }

    pub async fn lock_resource(
        &self,
        resource: &str,
    ) -> Result<tokio::sync::OwnedSemaphorePermit, String> {
        let semaphore = {
            let mut locks = self.locks.lock().await;
            locks.retain(|_, lock| lock.strong_count() > 0);
            if let Some(lock) = locks.get(resource).and_then(std::sync::Weak::upgrade) {
                lock
            } else {
                let lock = Arc::new(tokio::sync::Semaphore::new(1));
                locks.insert(resource.into(), Arc::downgrade(&lock));
                lock
            }
        };
        semaphore
            .try_acquire_owned()
            .map_err(|_| "Another operation is already using this container".into())
    }

    pub async fn check_cancel(&self, id: &str) -> Result<(), String> {
        if self.get(id).await.is_some_and(|j| j.cancel_requested) {
            Err("Cancellation requested at a safe checkpoint".into())
        } else {
            Ok(())
        }
    }

    pub async fn request_cancel(&self, id: &str) -> Result<(), String> {
        let serial = self.event_serial.lock().await;
        let snapshot = {
            let mut jobs = self.jobs.write().await;
            let job = jobs.get_mut(id).ok_or("Unknown job")?;
            if !job.cancellable || !matches!(job.status.as_str(), "queued" | "running") {
                return Err("This operation cannot be cancelled in its current state".into());
            }
            job.cancel_requested = true;
            job.clone()
        };
        self.db.save_job(&snapshot, None).await?;
        drop(serial);
        self.event(id, "warn", "CANCEL_REQUESTED", "Cancellation requested. The current Proxmox task will finish before stopping at a safe checkpoint.").await
    }

    pub async fn finish_error(&self, id: &str, error: &str) {
        let cancelled = error.starts_with("Cancellation requested");
        let _ = self
            .event(
                id,
                "error",
                if cancelled { "CANCELLED" } else { "FAILED" },
                error,
            )
            .await;
    }
}

pub async fn cancel_job(
    _auth: crate::RequireAuth,
    axum::extract::State(state): axum::extract::State<Arc<crate::AppState>>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<axum::Json<Value>, (axum::http::StatusCode, String)> {
    state
        .ansible
        .request_cancel(&id)
        .await
        .map_err(|e| (axum::http::StatusCode::CONFLICT, e))?;
    Ok(axum::Json(json!({"status":"cancel_requested"})))
}

#[derive(Deserialize)]
pub struct JobQuery {
    #[serde(default = "default_limit")]
    limit: usize,
    #[serde(default)]
    offset: usize,
    status: Option<String>,
}
fn default_limit() -> usize {
    200
}
pub async fn list_jobs(
    _auth: crate::RequireAuth,
    axum::extract::State(state): axum::extract::State<Arc<crate::AppState>>,
    axum::extract::Query(q): axum::extract::Query<JobQuery>,
) -> Result<axum::Json<Value>, (axum::http::StatusCode, String)> {
    if !(1..=200).contains(&q.limit)
        || q.offset > 1_000_000
        || q.status.as_deref().is_some_and(|s| {
            ![
                "queued",
                "running",
                "succeeded",
                "failed",
                "interrupted",
                "cancelled",
            ]
            .contains(&s)
        })
    {
        return Err((
            axum::http::StatusCode::BAD_REQUEST,
            "Invalid job page or status".into(),
        ));
    }
    state
        .ansible
        .page(q.limit, q.offset, q.status.as_deref())
        .await
        .map(|j| axum::Json(json!(j)))
        .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e))
}
pub async fn get_job(
    _auth: crate::RequireAuth,
    axum::extract::State(state): axum::extract::State<Arc<crate::AppState>>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<axum::Json<Value>, (axum::http::StatusCode, String)> {
    state
        .ansible
        .try_get(&id)
        .await
        .map_err(|e| (axum::http::StatusCode::SERVICE_UNAVAILABLE, e))?
        .map(|j| axum::Json(json!(j)))
        .ok_or((axum::http::StatusCode::NOT_FOUND, "Unknown job".into()))
}

pub fn start_retention(engine: Arc<JobEngine>) {
    tokio::spawn(async move {
        let mut timer = tokio::time::interval(std::time::Duration::from_secs(86400));
        loop {
            timer.tick().await;
            if let Err(e) = engine.prune_history().await {
                tracing::error!("Job retention: {}", e);
            }
        }
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    async fn fixture() -> Arc<crate::db::DbBackend> {
        let (db, _) = crate::db::DbBackend::init(Some("sqlite::memory:".into()))
            .await
            .unwrap();
        db.migrate_metadata().await.unwrap();
        Arc::new(db)
    }
    #[tokio::test]
    async fn unavailable_history_is_an_error_not_an_expired_job() {
        let db = fixture().await;
        let engine = JobEngine::new(db.clone()).await.unwrap();
        let id = engine.create("deploy", "web").await.unwrap();
        engine.event(&id, "ok", "COMPLETE", "done").await.unwrap();
        if let crate::db::DbBackend::Sqlite(pool) = &*db {
            pool.close().await;
        }
        assert!(engine.try_get(&id).await.is_err());
    }
    #[tokio::test]
    async fn duplicate_submission_is_atomic_persistent_and_parameter_bound() {
        let db = fixture().await;
        let first = JobEngine::new(db.clone()).await.unwrap();
        let second = JobEngine::new(db.clone()).await.unwrap();
        let (a, b) = tokio::join!(
            first.create_deployment("web", Some("client-request"), "hash-a"),
            second.create_deployment("web", Some("client-request"), "hash-a")
        );
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!(a.0, b.0);
        assert_ne!(a.1, b.1);
        assert_eq!(db.job_page(200, 0, None).await.unwrap().len(), 1);
        assert!(
            first
                .create_deployment("web", Some("client-request"), "hash-b")
                .await
                .is_err()
        );
        let restarted = JobEngine::new(db.clone()).await.unwrap();
        let replay = restarted
            .create_deployment("web", Some("client-request"), "hash-a")
            .await
            .unwrap();
        assert_eq!(replay, (a.0.clone(), false));
        assert_eq!(restarted.get(&a.0).await.unwrap().status, "interrupted");
    }
    #[tokio::test]
    async fn legacy_history_is_migrated_paged_and_not_cached() {
        let db = fixture().await;
        for n in 0..65 {
            let id = format!("legacy_{n:03}");
            let job = Job {
                id: id.clone(),
                kind: "deploy".into(),
                resource: "web".into(),
                status: if n == 0 { "interrupted" } else { "succeeded" }.into(),
                created_at: n,
                updated_at: n,
                events: vec![TaskEvent {
                    task_id: id.clone(),
                    sequence: 1,
                    timestamp: n.to_string(),
                    level: "ok".into(),
                    step: "COMPLETE".into(),
                    message: "legacy event".into(),
                }],
                sequence: 1,
                cancel_requested: false,
                cancellable: true,
            };
            db.put_record("job", &id, &json!(job)).await.unwrap();
        }
        let engine = JobEngine::new(db.clone()).await.unwrap();
        assert!(db.list_records("job").await.unwrap().is_empty());
        assert!(engine.jobs.read().await.is_empty());
        let page = engine.page(10, 10, None).await.unwrap();
        assert_eq!(page.len(), 10);
        assert_eq!(page[0].id, "legacy_054");
        assert_eq!(engine.get("legacy_064").await.unwrap().events.len(), 1);
        db.prune_jobs(100).await.unwrap();
        assert_eq!(engine.page(200, 0, None).await.unwrap().len(), 1);
        assert_eq!(
            engine.get("legacy_000").await.unwrap().status,
            "interrupted"
        );
        assert!(engine.get("legacy_064").await.is_none());
    }
    #[tokio::test]
    async fn event_replay_is_bounded_and_retained_requests_cannot_redeploy() {
        let db = fixture().await;
        let engine = JobEngine::new(db.clone()).await.unwrap();
        let (id, _) = engine
            .create_deployment("web", Some("retained-key"), "hash")
            .await
            .unwrap();
        for _ in 0..410 {
            engine
                .event(&id, "task", "CREATE", "progress")
                .await
                .unwrap();
        }
        engine.event(&id, "ok", "COMPLETE", "done").await.unwrap();
        let job = engine.get(&id).await.unwrap();
        assert_eq!(job.events.len(), 400);
        assert_eq!(job.events.last().unwrap().sequence, 411);
        assert!(engine.jobs.read().await.is_empty());
        db.prune_jobs(crate::runtime::now() + 1).await.unwrap();
        assert!(engine.get(&id).await.is_none());
        assert_eq!(
            engine
                .create_deployment("web", Some("retained-key"), "hash")
                .await
                .unwrap(),
            (id, false)
        );
        assert!(engine.jobs.read().await.is_empty());
    }
    #[tokio::test]
    async fn manager_updates_wait_for_jobs_and_prevent_new_jobs_until_released() {
        let (db, _) = crate::db::DbBackend::init(Some("sqlite::memory:".into()))
            .await
            .unwrap();
        let db = Arc::new(db);
        db.migrate_metadata().await.unwrap();
        let engine = JobEngine::new(db).await.unwrap();
        let id = engine.create("deploy", "web").await.unwrap();
        assert!(engine.begin_maintenance().await.is_err());
        engine
            .event(&id, "info", "COMPLETE", "finished")
            .await
            .unwrap();
        engine.begin_maintenance().await.unwrap();
        assert!(engine.create("backup", "database").await.is_err());
        assert!(engine.begin_maintenance().await.is_err());
        engine.end_maintenance().await;
        assert!(engine.create("backup", "database").await.is_ok());
    }
    #[tokio::test]
    async fn cancellation_and_resource_locks_are_explicit_and_persistent() {
        let (db, _) = crate::db::DbBackend::init(Some("sqlite::memory:".into()))
            .await
            .unwrap();
        let db = Arc::new(db);
        db.migrate_metadata().await.unwrap();
        let engine = JobEngine::new(db.clone()).await.unwrap();
        let guard = engine.lock_resource("lxc:100").await.unwrap();
        assert!(engine.lock_resource("lxc:100").await.is_err());
        assert!(engine.lock_resource("lxc:101").await.is_ok());
        drop(guard);
        assert!(engine.lock_resource("lxc:100").await.is_ok());
        let id = engine.create("deploy", "web").await.unwrap();
        engine.request_cancel(&id).await.unwrap();
        assert!(engine.check_cancel(&id).await.is_err());
        engine
            .finish_error(&id, "Cancellation requested at a safe checkpoint")
            .await;
        assert_eq!(engine.get(&id).await.unwrap().status, "cancelled");
        assert!(engine.request_cancel(&id).await.is_err());
        let restored = JobEngine::new(db).await.unwrap();
        assert_eq!(restored.get(&id).await.unwrap().status, "cancelled");
        assert!(restored.get(&id).await.unwrap().cancel_requested);
    }
    #[tokio::test]
    async fn jobs_persist_and_interrupted_jobs_are_not_successful() {
        let (db, _) = crate::db::DbBackend::init(Some("sqlite::memory:".into()))
            .await
            .unwrap();
        let db = Arc::new(db);
        db.migrate_metadata().await.unwrap();
        let engine = JobEngine::new(db.clone()).await.unwrap();
        let id = engine.create("deploy", "web").await.unwrap();
        engine
            .event(&id, "task", "CREATE", "Creating")
            .await
            .unwrap();
        let restarted = JobEngine::new(db.clone()).await.unwrap();
        assert_eq!(restarted.get(&id).await.unwrap().status, "interrupted");
        let id2 = restarted.create("backup", "db").await.unwrap();
        restarted
            .event(&id2, "ok", "COMPLETE", "Done")
            .await
            .unwrap();
        assert_eq!(
            JobEngine::new(db)
                .await
                .unwrap()
                .get(&id2)
                .await
                .unwrap()
                .status,
            "succeeded"
        );
    }
}

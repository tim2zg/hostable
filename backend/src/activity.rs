//! Bounded, shared node overview. GET only, including Proxmox's cached APT list.
use crate::{AppState, RequireAuth};
use axum::{Extension, Json, extract::State};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

#[derive(Default)]
pub(crate) struct Cache {
    // The dashboard shows only this manager's configured default node.
    last: Mutex<Option<(Instant, Value)>>,
}
fn short(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().filter(|c| !c.is_control()).take(128).collect())
}

fn tasks(rows: &Value) -> Option<Vec<Value>> {
    let mut list: Vec<Value> = rows
        .as_array()?
        .iter()
        .filter_map(|row| {
            let kind = short(&row["type"])?;
            let start = row["starttime"].as_u64()?;
            let end = row["endtime"].as_u64();
            let vmid = row["id"]
                .as_u64()
                .or_else(|| row["id"].as_str()?.parse().ok())
                .filter(|id| *id >= 100 && *id <= 999999999);
            // PVE may include raw error text or sensitive command options in status.
            let status = match row["status"].as_str() {
                Some("OK") => Some("OK"),
                Some(s) if s.starts_with("WARN") => Some("Warning"),
                Some("RUNNING") | None if end.is_none() => None,
                _ => Some("Failed"),
            };
            Some(json!({"type":kind,"vmid":vmid,"starttime":start,"endtime":end,"status":status}))
        })
        .collect();
    list.sort_by_key(|r| std::cmp::Reverse(r["starttime"].as_u64()));
    list.truncate(16);
    Some(list)
}

fn packages(rows: &Value) -> Option<Vec<Value>> {
    let mut list = Vec::new();
    for row in rows.as_array()? {
        let name = short(&row["Package"])?;
        let version = short(&row["Version"])?;
        list.push(json!({"name":name,"current":short(&row["OldVersion"]),"version":version}));
    }
    Some(list)
}

pub(crate) async fn overview(
    _auth: RequireAuth,
    State(state): State<Arc<AppState>>,
    Extension(cache): Extension<Arc<Cache>>,
) -> Json<Value> {
    let mut guard = cache.last.lock().await;
    if let Some((at, stored)) = &*guard {
        if at.elapsed() < Duration::from_secs(20) {
            return Json(stored.clone());
        }
    }
    let node = &state.default_node;
    let (history, system, pending) = tokio::join!(
        state
            .proxmox
            .overview_data(node, "tasks?limit=16&source=all"),
        state.proxmox.overview_data(node, "status"),
        state.proxmox.overview_data(node, "apt/update")
    );
    let data = json!({"data":history.as_ref().and_then(tasks),
        "pveVersion":system.as_ref().and_then(|s|short(&s["pveversion"])),
        "updates":pending.as_ref().and_then(packages)});
    *guard = Some((Instant::now(), data.clone()));
    Json(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exclude_upid_credentials_and_freeform_task_errors() {
        let rows = json!([{"type":"vzdump","id":"","starttime":1,"endtime":8,"status":"error secret","upid":"secret","user":"secret"},
            {"type":"vzstart","id":"123","starttime":10,"status":"RUNNING"}]);
        let results = tasks(&rows).unwrap();
        assert_eq!(results[0]["vmid"], 123);
        assert!(results[0]["status"].is_null());
        assert_eq!(results[1]["status"], "Failed");
        assert!(!json!(results).to_string().contains("secret"));
        assert_eq!(packages(&Value::Null), None);
        assert_eq!(packages(&json!([])), Some(Vec::new()));
    }
}

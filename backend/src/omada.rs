//! One-click Omada maintenance with a per-guest, forced-command node key.
use crate::{
    AppState, RequireAuth,
    ansible::AnsibleDeployParams,
    runtime,
    workloads::{self, Workload},
};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::Response,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

type Error = (StatusCode, String);
fn bad(e: String) -> Error {
    (StatusCode::BAD_REQUEST, e)
}

pub fn eligible(p: &AnsibleDeployParams) -> bool {
    p.ostemplate
        .as_deref()
        .and_then(|s| s.split_once(":vztmpl/"))
        .is_some_and(|(_, f)| {
            f.starts_with("alpine-")
                && f.contains("-omada_")
                && f.ends_with("_amd64.tar.xz")
                && !f.contains('/')
        })
        && p.mountpoints.len() == 1
        && p.mountpoints[0].container == "/var/lib/omada"
        && !p.mountpoints[0].ro
        && p.mountpoints[0].storage.is_some()
        && p.mountpoints[0].host.is_none()
        && p.app_port == Some(8043)
}

fn version(v: &str) -> bool {
    v.split('.').count() == 4
        && v.split('.')
            .all(|s| !s.is_empty() && s.len() <= 6 && s.bytes().all(|b| b.is_ascii_digit()))
}

pub async fn command(
    s: &AppState,
    w: &Workload,
    action: &str,
    target: &str,
) -> Result<Value, String> {
    let vmid = w.active.vmid;
    if !crate::ansible::identifier(&w.active.owner)
        || !matches!(
            action,
            "inspect" | "stage" | "pause" | "activate" | "resume" | "verify"
        )
        || !(target == "-" || version(target))
    {
        return Err("Invalid Omada update request".into());
    }
    workloads::owned(s, &w.node, vmid, &w.active.owner).await?;
    let dir = runtime::data_dir().join("omada").join(vmid.to_string());
    let node = std::fs::read_to_string(dir.join("node"))
        .map_err(|_| format!("Run enable-omada.sh for CT {vmid} once on its Proxmox node."))?;
    if node.trim() != w.node {
        return Err("Omada node changed. Reconnect the guest on its current node.".into());
    }
    let mut cmd = tokio::process::Command::new("ssh");
    cmd.kill_on_drop(true)
        .args([
            "-F",
            "/dev/null",
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "IdentitiesOnly=yes",
            "-o",
            "ConnectTimeout=8",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "GlobalKnownHostsFile=/dev/null",
            "-o",
            "UpdateHostKeys=no",
            "-o",
        ])
        .arg(format!(
            "UserKnownHostsFile={}",
            dir.join("known_hosts").display()
        ))
        .arg("-i")
        .arg(dir.join("id_ed25519"))
        .arg("-o")
        .arg(format!("HostKeyAlias={}", w.node))
        .arg(format!(
            "root@{}",
            std::fs::read_to_string(dir.join("address"))
                .map_err(|_| "Missing node address")?
                .trim()
                .parse::<std::net::IpAddr>()
                .map_err(|_| "Invalid node address")?
        ))
        .arg(format!(
            "omada-v1 {} {} {} {}",
            vmid, w.active.owner, action, target
        ));
    let output = tokio::time::timeout(
        Duration::from_secs(if action == "stage" { 990 } else { 260 }),
        cmd.output(),
    )
    .await
    .map_err(|_| "Omada helper timed out. Inspect the operation before retrying.")?
    .map_err(|_| "Cannot start the Omada node connection")?;
    if !output.status.success() {
        return Err("Cannot access the restricted Omada helper. Check the node, guest ID and pinned SSH key.".into());
    }
    let result: Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| "Invalid response from the Omada helper")?;
    if result["ok"] != true {
        return Err(result["error"]
            .as_str()
            .unwrap_or("Omada maintenance failed")
            .chars()
            .take(240)
            .collect());
    }
    if action == "verify" && result["current"] != target {
        return Err("Omada returned an unexpected version".into());
    }
    Ok(result)
}

pub async fn inspect(s: &AppState, w: &Workload) -> Result<Value, String> {
    if !eligible(&workloads::request(&w.active.spec)?) {
        return Err("This workload is not a managed Alpine Omada controller".into());
    }
    if w.operation.is_some() || w.status != "ready" {
        return Err("Omada must be ready with no other operation in progress.".into());
    }
    if s.proxmox.get_lxc_status(&w.node, w.active.vmid).await?["data"]["status"] != "running" {
        return Err("Start the Omada controller before updating.".into());
    }
    command(s, w, "inspect", "-").await
}

pub async fn status(
    _: RequireAuth,
    State(s): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Error> {
    let w = workloads::load(&s, &id).await.map_err(bad)?;
    let mut info = inspect(&s, &w).await.map_err(bad)?;
    let stores = s.proxmox.get_storages(&w.node).await.map_err(bad)?;
    let pools: Vec<_> = stores["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| {
            r["active"] != 0
                && r["active"] != false
                && r["enabled"] != 0
                && r["content"]
                    .as_str()
                    .is_some_and(|x| x.split(',').any(|v| v == "backup"))
        })
        .filter_map(|r| r["storage"].as_str())
        .collect();
    info["pools"] = json!(pools);
    info["preferred"] = json!(w.update.backup_storage);
    Ok(Json(info))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    version: String,
    backup_storage: String,
}

pub async fn update(
    _: RequireAuth,
    State(s): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(choice): Json<Selection>,
) -> Result<Response, Error> {
    let Json(preview) = workloads::plan_core(
        s.clone(),
        id.clone(),
        workloads::PlanRequest {
            mode: "omada".into(),
            image: Some(choice.version),
            backup_storage: Some(choice.backup_storage),
            database_id: None,
        },
    )
    .await?;
    let plan_id = preview["plan"]["id"]
        .as_str()
        .ok_or_else(|| bad("Missing update plan".into()))?
        .to_owned();
    workloads::apply_core(s, id, workloads::ApplyRequest { plan_id }).await
}

//! Narrow power-only exception to the manager's audit mode. Identity bindings
//! are set by the operator at startup, never by a remote browser.
use crate::{AppState, RequireAuth, pve_read_only};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Guest {
    vmid: u32,
    node: String,
    name: String,
    r#type: String,
}
#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Action {
    Start,
    Shutdown,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Change {
    action: Action,
    confirmation: u32,
    node: String,
    name: String,
    r#type: String,
}

type Error = (StatusCode, &'static str);
const DENIED: Error = (
    StatusCode::FORBIDDEN,
    "Power control is not authorized for this guest.",
);
const STALE: Error = (
    StatusCode::CONFLICT,
    "The guest identity or state changed, or the guest is locked. Refresh and review it.",
);
const UNAVAILABLE: Error = (
    StatusCode::BAD_GATEWAY,
    "Cannot verify current guest status. No power command was sent.",
);
const UNKNOWN: Error = (
    StatusCode::BAD_GATEWAY,
    "Could not confirm completion. Check Proxmox tasks and the guest's current status before trying again.",
);

fn bindings(value: &str) -> Option<Vec<Guest>> {
    let entries: Vec<Guest> = serde_json::from_str(value).ok()?;
    let mut seen = std::collections::HashSet::new();
    (entries.len() <= 256
        && entries.iter().all(|e| {
            (100..=999999999).contains(&e.vmid)
                && seen.insert(e.vmid)
                && crate::proxmox::valid_hostname(&e.node)
                && matches!(e.r#type.as_str(), "lxc" | "qemu")
                && !e.name.trim().is_empty()
                && e.name.len() <= 255
                && !e.name.chars().any(char::is_control)
        }))
    .then_some(entries)
}

static GUESTS: LazyLock<Vec<Guest>> = LazyLock::new(|| {
    let Ok(value) = std::env::var("HOSTABLE_POWER_GUESTS") else {
        return Vec::new();
    };
    bindings(&value).unwrap_or_else(|| {
        tracing::warn!("Invalid HOSTABLE_POWER_GUESTS. Guest power access is disabled.");
        Vec::new()
    })
});

pub(crate) fn own_shutdown(vmid: u32, action: Action) -> bool {
    matches!(action, Action::Shutdown)
        && std::env::var("HOSTABLE_MANAGER_VMID")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            == Some(vmid)
}
pub(crate) fn unlocked(row: &Value) -> bool {
    let unset = |v: &Value| v.is_null() || v == false || v == 0 || v == "0" || v == "";
    unset(&row["template"]) && unset(&row["lock"]) && unset(&row["ha"]["managed"])
}
pub(crate) fn safe_state(row: &Value) -> bool {
    unlocked(row)
        && matches!(row["status"].as_str(), Some("running" | "stopped"))
        && (!row["qmpstatus"].is_string() || row["qmpstatus"] == row["status"])
}

pub(crate) fn id(row: &Value) -> Option<u64> {
    row["vmid"]
        .as_u64()
        .or_else(|| row["vmid"].as_str()?.parse().ok())
}
fn matches_row(g: &Guest, row: &Value) -> bool {
    id(row) == Some(g.vmid.into())
        && row["node"] == g.node
        && row["name"] == g.name
        && row["type"] == g.r#type
        && safe_state(row)
}
pub(crate) fn allowed(row: &Value) -> bool {
    in_scope(row)
        && (row["status"] != "stopped"
            || id(row).is_some_and(|v| crate::secureweb_app::direct_start_visible(v as u32)))
}
pub(crate) fn in_scope(row: &Value) -> bool {
    GUESTS.iter().any(|g| matches_row(g, row))
}

pub(crate) async fn change(
    _auth: RequireAuth,
    State(s): State<Arc<AppState>>,
    Path(vmid): Path<u32>,
    Json(req): Json<Change>,
) -> Result<Json<Value>, Error> {
    if !pve_read_only() || req.confirmation != vmid {
        return Err(DENIED);
    }
    let g = GUESTS
        .iter()
        .find(|g| {
            g.vmid == vmid && g.node == req.node && g.r#type == req.r#type && g.name == req.name
        })
        .ok_or(DENIED)?;
    let secureweb_guard = if matches!(req.action, Action::Start) {
        crate::secureweb_app::start_guard(&s, vmid).await?
    } else {
        None
    };
    let guest_guard = crate::workloads::guest_operation_guard(&s, vmid)
        .await
        .map_err(|_| {
            (
                StatusCode::CONFLICT,
                "An operation or retained revision prevents this guest change.",
            )
        })?;
    let resources = tokio::time::timeout(Duration::from_secs(8), s.proxmox.get_cluster_resources())
        .await
        .map_err(|_| UNAVAILABLE)?
        .map_err(|_| UNAVAILABLE)?;
    let rows = resources["data"].as_array().ok_or(UNAVAILABLE)?;
    let expected = match req.action {
        Action::Start => "stopped",
        Action::Shutdown => "running",
    };
    if !rows
        .iter()
        .any(|r| r["type"] == "node" && r["node"] == g.node && r["status"] == "online")
        || !rows
            .iter()
            .any(|r| matches_row(g, r) && r["status"] == expected)
    {
        return Err(STALE);
    }
    let current = s
        .proxmox
        .power_status(&g.node, &g.r#type, vmid)
        .await
        .ok_or(UNAVAILABLE)?;
    if !safe_state(&current)
        || current["name"] != g.name
        || current["status"] != expected
        || (!current["vmid"].is_null() && id(&current) != Some(vmid.into()))
    {
        return Err(STALE);
    }

    // Do not retry a submission on transport failure, or escalate a shutdown to stop.
    tracing::info!(vmid, action=?req.action, "Submitting scoped guest power action");
    // A client disconnect must not release the migration lock while the
    // original gateway is starting. Ordinary guest operations stay inline.
    let paired = secureweb_guard.is_some();
    let action = req.action;
    let submit = async move {
        let _guards = (secureweb_guard, guest_guard);
        tokio::time::timeout(
            Duration::from_secs(100),
            s.proxmox.graceful_power(&g.node, &g.r#type, vmid, action),
        )
        .await
    };
    let outcome = if paired {
        tokio::spawn(submit).await.map_err(|_| UNKNOWN)?
    } else {
        submit.await
    };
    if !matches!(outcome, Ok(Ok(()))) {
        tracing::warn!(vmid,action=?req.action,"Guest power task did not confirm success");
        return Err(UNKNOWN);
    }
    let status = if own_shutdown(vmid, req.action) {
        "submitted"
    } else {
        "ok"
    };
    Ok(Json(json!({"status":status,"vmid":vmid})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_identities_and_fail_closed() {
        let row = json!({"vmid":207,"node":"lab","name":"demo","type":"lxc"});
        let parsed = bindings(&json!([row]).to_string()).unwrap();
        let mut live = row.clone();
        live["status"] = json!("stopped");
        assert!(matches_row(&parsed[0], &live));
        for (key, value) in [
            ("node", json!("elsewhere")),
            ("name", json!("other")),
            ("type", json!("qemu")),
            ("vmid", json!(208)),
            ("lock", json!("backup")),
            ("template", json!(1)),
            ("ha", json!({"managed":1})),
            ("status", json!("unknown")),
        ] {
            let mut other = live.clone();
            other[key] = value;
            assert!(!matches_row(&parsed[0], &other));
        }
        assert!(bindings(&json!([row, row]).to_string()).is_none());
        assert!(bindings(&json!([row,{"vmid":206}]).to_string()).is_none());
        assert!(bindings("*").is_none());
    }
}

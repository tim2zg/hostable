//! Operator-staged SecureWeb migration. An install starts exactly one prepared
//! LXC. The application payload and its credentials never traverse this API.
use crate::{AppState, RequireAuth, power, runtime};
use axum::{Json, extract::State, http::StatusCode};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs::OpenOptions, io::Read, sync::Arc, time::Duration};
use tokio::{
    sync::{Mutex, MutexGuard},
    time::timeout,
};

type Error = (StatusCode, &'static str);
const INVALID: Error = (
    StatusCode::SERVICE_UNAVAILABLE,
    "Check secureweb-install.json, its ownership and its private permissions.",
);
const UNAVAILABLE: Error = (
    StatusCode::SERVICE_UNAVAILABLE,
    "Unable to verify the staged guests. Check node availability and audit access.",
);
const BUSY: Error = (
    StatusCode::CONFLICT,
    "A SecureWeb power operation is in progress. Refresh before trying again.",
);
const CHANGED: Error = (
    StatusCode::CONFLICT,
    "SecureWeb guest identity, power scope or state changed. Review the deployment.",
);
const MARKER: Error = (
    StatusCode::CONFLICT,
    "The target must be the original unprivileged SecureWeb container with its staging marker.",
);
const UNKNOWN: Error = (
    StatusCode::BAD_GATEWAY,
    "Proxmox could not confirm the start. Check the target and task history before retrying.",
);
static START: Mutex<()> = Mutex::const_new(());

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    vmid: u32,
    node: String,
    name: String,
}
#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Manifest {
    source: Endpoint,
    target: Endpoint,
    marker: String,
    version: String,
    origin: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Install {
    vmid: u32,
    source_vmid: u32,
    version: String,
}

impl Endpoint {
    fn valid(&self) -> bool {
        (100..=999999999).contains(&self.vmid)
            && crate::proxmox::valid_hostname(&self.node)
            && !self.name.trim().is_empty()
            && self.name.len() <= 255
            && !self.name.chars().any(char::is_control)
    }
    fn summary(&self, status: &str) -> Value {
        json!({"vmid":self.vmid,"node":self.node,"name":self.name,"status":status})
    }
    fn inventory(&self, rows: &[Value]) -> Result<(), Error> {
        let online = rows
            .iter()
            .any(|r| r["type"] == "node" && r["node"] == self.node && r["status"] == "online");
        let mut same_id = rows
            .iter()
            .filter(|r| power::id(r) == Some(self.vmid.into()));
        let row = same_id.next().ok_or(CHANGED)?;
        if !online
            || same_id.next().is_some()
            || row["type"] != "lxc"
            || row["node"] != self.node
            || row["name"] != self.name
            || !power::in_scope(row)
        {
            return Err(CHANGED);
        }
        Ok(())
    }
    fn check_status(&self, row: &Value) -> Result<&'static str, Error> {
        if !power::safe_state(row)
            || row["name"] != self.name
            || (!row["vmid"].is_null() && power::id(row) != Some(self.vmid.into()))
            || (!row["node"].is_null() && row["node"] != self.node)
            || (!row["type"].is_null() && row["type"] != "lxc")
        {
            return Err(CHANGED);
        }
        match row["status"].as_str() {
            Some("running") => Ok("running"),
            Some("stopped") => Ok("stopped"),
            _ => Err(CHANGED),
        }
    }
}

impl Manifest {
    fn valid(&self) -> bool {
        let Some(nonce) = self.marker.strip_prefix("hostable-secureweb-") else {
            return false;
        };
        let Ok(url) = Url::parse(&self.origin) else {
            return false;
        };
        let Some(authority) = self.origin.trim_end_matches('/').strip_prefix("https://") else {
            return false;
        };
        self.source.valid()
            && self.target.valid()
            && self.source.vmid != self.target.vmid
            && (8..=128).contains(&nonce.len())
            && nonce
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            && (1..=64).contains(&self.version.len())
            && self
                .version
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
            && url.scheme() == "https"
            && url.host_str().is_some()
            && url.path() == "/"
            && url.port() != Some(0)
            && !authority.contains(['@', '/', '\\', '#', '?', '%'])
            && !authority
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
    }
    fn verify_target(&self, row: &Value) -> Result<(), Error> {
        if row["hostname"] != self.target.name
            || !(row["unprivileged"] == 1
                || row["unprivileged"] == true
                || row["unprivileged"] == "1")
            || !row["description"]
                .as_str()
                .is_some_and(|s| s.lines().any(|l| l.trim() == self.marker))
            || !power::unlocked(row)
        {
            return Err(MARKER);
        }
        Ok(())
    }
    async fn inspect(&self, s: &AppState) -> Result<(&'static str, &'static str), Error> {
        if !crate::pve_read_only() {
            return Err(CHANGED);
        }
        let pve = &s.proxmox;
        let inventory = pve.get_cluster_resources().await.map_err(|_| UNAVAILABLE)?;
        let rows = inventory["data"].as_array().ok_or(UNAVAILABLE)?;
        self.source.inventory(rows)?;
        self.target.inventory(rows)?;
        let (from, to, conf) = tokio::join!(
            pve.power_status(&self.source.node, "lxc", self.source.vmid),
            pve.power_status(&self.target.node, "lxc", self.target.vmid),
            pve.get_lxc_config(&self.target.node, self.target.vmid)
        );
        self.verify_target(&conf.map_err(|_| UNAVAILABLE)?["data"])?;
        let source = self.source.check_status(&from.ok_or(UNAVAILABLE)?)?;
        let target = self.target.check_status(&to.ok_or(UNAVAILABLE)?)?;
        for (id, state) in [(self.source.vmid, source), (self.target.vmid, target)] {
            if !rows
                .iter()
                .any(|r| power::id(r) == Some(id.into()) && r["status"] == state)
            {
                return Err(CHANGED);
            }
        }
        Ok((source, target))
    }
    async fn states(&self, s: &AppState) -> Result<(&'static str, &'static str), Error> {
        timeout(Duration::from_secs(12), self.inspect(s))
            .await
            .map_err(|_| UNAVAILABLE)?
    }
    async fn probe(&self) -> Option<bool> {
        let mut builder = Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(5));
        if let Some(path) = std::env::var_os("HOSTABLE_SECUREWEB_APP_CA_CERT") {
            let ca = std::fs::read(path).ok()?;
            builder = builder.add_root_certificate(reqwest::Certificate::from_pem(&ca).ok()?);
        }
        let url = Url::parse(&self.origin).ok()?.join("/healthz").ok()?;
        let response = builder
            .build()
            .ok()?
            .get(url)
            .header("Cache-Control", "no-cache")
            .send()
            .await
            .ok()?;
        Some(
            response.status() == StatusCode::OK
                && response.headers().get("x-gateway-version")?.to_str().ok()? == self.version,
        )
    }
}

fn manifest() -> Result<Option<Manifest>, Error> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = match options.open(runtime::data_dir().join("secureweb-install.json")) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(INVALID),
    };
    let meta = file.metadata().map_err(|_| INVALID)?;
    if !meta.is_file() || meta.len() > 8192 {
        return Err(INVALID);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid takes no arguments and has no memory preconditions.
        if meta.mode() & 0o7777 != 0o600 || meta.uid() != unsafe { libc::geteuid() } {
            return Err(INVALID);
        }
    }
    let m: Manifest = serde_json::from_reader(file.take(8193)).map_err(|_| INVALID)?;
    if !m.valid() {
        return Err(INVALID);
    }
    Ok(Some(m))
}

// Hide the direct Start action on a staged destination. Keep shutdown available.
pub(crate) fn direct_start_visible(vmid: u32) -> bool {
    manifest().is_ok_and(|m| m.is_none_or(|m| m.target.vmid != vmid))
}

pub(crate) async fn start_guard(
    s: &AppState,
    vmid: u32,
) -> Result<Option<MutexGuard<'static, ()>>, Error> {
    let Some(m) = manifest()? else {
        return Ok(None);
    };
    if vmid == m.target.vmid {
        return Err((
            StatusCode::CONFLICT,
            "Start the staged guest from the SecureWeb app.",
        ));
    }
    if vmid != m.source.vmid {
        return Ok(None);
    }
    let guard = START.try_lock().map_err(|_| BUSY)?;
    if m.states(s).await? != ("stopped", "stopped") {
        return Err((
            StatusCode::CONFLICT,
            "Verify both guests are stopped before starting the original SecureWeb guest.",
        ));
    }
    Ok(Some(guard))
}

pub(crate) async fn status(
    _: RequireAuth,
    State(s): State<Arc<AppState>>,
) -> Result<Json<Value>, Error> {
    let Some(m) = manifest()? else {
        return Ok(Json(json!({"configured":false})));
    };
    let (from, to, phase, message) = match m.states(&s).await {
        Err((StatusCode::CONFLICT, message)) => ("unknown", "unknown", "blocked", message),
        Err(e) => return Err(e),
        Ok((a, b)) if a != "stopped" => (
            a,
            b,
            "blocked",
            "Stop the original guest before activating SecureWeb. Never run both tunnel copies.",
        ),
        Ok((a, b)) if START.try_lock().is_err() => (
            a,
            b,
            "starting",
            "A power operation is in progress. Waiting for Proxmox.",
        ),
        Ok((a, b)) if b == "stopped" => (
            a,
            b,
            "ready",
            "The original guest is stopped. The prepared Alpine guest is ready to start.",
        ),
        Ok((a, b)) => {
            if m.probe().await == Some(true) {
                (
                    a,
                    b,
                    "verified",
                    "The public gateway health check returned the expected version.",
                )
            } else {
                (
                    a,
                    b,
                    "running",
                    "The guest is running. Gateway health and version have not been verified.",
                )
            }
        }
    };
    Ok(Json(
        json!({"configured":true,"source":m.source.summary(from),"target":m.target.summary(to),
        "version":m.version,"origin":m.origin,"phase":phase,"can_install":phase=="ready","message":message}),
    ))
}

pub(crate) async fn install(
    _: RequireAuth,
    State(s): State<Arc<AppState>>,
    Json(req): Json<Install>,
) -> Result<(StatusCode, Json<Value>), Error> {
    let guard = START.try_lock().map_err(|_| BUSY)?;
    let m = manifest()?.ok_or(CHANGED)?;
    if req.vmid != m.target.vmid || req.source_vmid != m.source.vmid || req.version != m.version {
        return Err(CHANGED);
    }
    let source_lock = crate::workloads::guest_operation_guard(&s, m.source.vmid)
        .await
        .map_err(|_| BUSY)?;
    let target_lock = crate::workloads::guest_operation_guard(&s, m.target.vmid)
        .await
        .map_err(|_| BUSY)?;
    if m.states(&s).await? != ("stopped", "stopped") || manifest()?.as_ref() != Some(&m) {
        return Err(CHANGED);
    }
    let vmid = m.target.vmid;
    // Keep both locks until Proxmox returns, even if the dashboard disconnects.
    tokio::spawn(async move {
        let _guards = (guard, source_lock, target_lock);
        timeout(
            Duration::from_secs(100),
            s.proxmox
                .graceful_power(&m.target.node, "lxc", vmid, power::Action::Start),
        )
        .await
        .map_err(|_| UNKNOWN)?
        .map_err(|_| UNKNOWN)
    })
    .await
    .map_err(|_| UNKNOWN)??;
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"status":"submitted","vmid":vmid})),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_manifest_pins_a_bare_https_origin_and_exact_marker() {
        let base = json!({
            "source":{"vmid":201,"node":"lab","name":"legacy"},
            "target":{"vmid":212,"node":"lab","name":"new-gateway"},
            "version":"0.6.1",
            "marker":"hostable-secureweb-0123456789abcdef",
            "origin":"https://gateway.example.test:8443"
        });
        let manifest: Manifest = serde_json::from_value(base.clone()).unwrap();
        assert!(manifest.valid());
        for url in [
            "http://gateway.example.test",
            "https://key:secret@host",
            "https://host/base",
            "https://host/../",
            "https://host?a=b",
            "https://host#route",
        ] {
            let mut invalid = base.clone();
            invalid["origin"] = json!(url);
            assert!(!serde_json::from_value::<Manifest>(invalid).unwrap().valid());
        }
        let mut target = json!({"description":" hostable-secureweb-0123456789abcdef ", "unprivileged":1,"hostname":"new-gateway"});
        assert!(manifest.verify_target(&target).is_ok());
        target["description"] = json!("prefix hostable-secureweb-0123456789abcdef");
        assert!(manifest.verify_target(&target).is_err());
    }
}

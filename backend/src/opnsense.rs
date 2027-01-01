//! Verified HTTPS by default. A pinned private HTTP firewall can provide monitoring only.
mod connection;
mod network;
use crate::{AppState, RequireAuth, runtime};
use axum::{
    Extension, Json, Router,
    http::StatusCode,
    routing::{get, post},
};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, RwLock};

type Error = (StatusCode, &'static str);
type Reply = Result<Json<Value>, Error>;
type Shared = Extension<Arc<Integration>>;
const STATUS: &str = "core/firmware/status";
const RUNNING: &str = "core/firmware/running";
const BUSY: Error = (
    StatusCode::CONFLICT,
    "An OPNsense firmware operation is in progress.",
);
const STALE: Error = (
    StatusCode::CONFLICT,
    "Check for updates again and review the current package list.",
);
const INVALID: Error = (
    StatusCode::BAD_GATEWAY,
    "Unexpected response from the OPNsense API.",
);
const DISABLED: Error = (
    StatusCode::FORBIDDEN,
    "OPNsense installation is disabled on this manager.",
);

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Config {
    url: String,
    key: String,
    secret: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    ca_cert: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ca_pem: Option<String>,
    #[serde(default)]
    lan_only: bool,
    #[serde(default)]
    allow_updates: bool,
    #[serde(default)]
    allow_http: bool,
}

struct Appliance {
    origin: Url,
    config: Config,
    http: Client,
}

struct Review {
    id: String,
    created: Instant,
    snapshot: Value,
}

#[derive(Default)]
struct Firmware {
    review: Option<Review>,
    checked_at: Option<u64>,
    submitted: Option<Instant>,
}

struct Integration {
    appliance: RwLock<Result<Option<Arc<Appliance>>, &'static str>>,
    setup: Mutex<()>,
    firmware: Mutex<Firmware>,
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/dashboard", get(dashboard))
        .route("/network/{view}", get(network::list))
        .route("/connection/test", post(connection::test))
        .route("/connection", post(connection::save))
        .layer(axum::extract::DefaultBodyLimit::max(64 * 1024))
        .route("/firmware", get(firmware))
        .route("/firmware/check", post(check))
        .route("/firmware/install", post(install))
        .layer(Extension(Arc::new(Integration {
            appliance: RwLock::new(Appliance::load().map(|api| api.map(Arc::new))),
            setup: Mutex::default(),
            firmware: Mutex::default(),
        })))
}

impl Integration {
    async fn configured(&self) -> Result<Option<Arc<Appliance>>, Error> {
        self.appliance
            .read()
            .await
            .clone()
            .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))
    }
    async fn required(&self) -> Result<Arc<Appliance>, Error> {
        self.configured()
            .await?
            .ok_or((StatusCode::CONFLICT, "Connect OPNsense first."))
    }
}

impl Appliance {
    fn load() -> Result<Option<Self>, &'static str> {
        let file = runtime::data_dir().join("opnsense.json");
        let bytes = match fs::read(file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("Cannot read the manager's opnsense.json."),
        };
        let config: Config =
            serde_json::from_slice(&bytes).map_err(|_| "Check the format of opnsense.json.")?;
        Self::build(config).map(Some)
    }

    fn build(config: Config) -> Result<Self, &'static str> {
        let origin = Url::parse(&config.url).map_err(|_| "Invalid OPNsense URL.")?;
        if origin.scheme() == "http" {
            if !connection::http_allowed(&config, &origin) {
                return Err(
                    "Use HTTPS. HTTP monitoring requires the exact manager-approved private origin, explicit consent, no CA and disabled updates.",
                );
            }
        } else if config.allow_http
            || origin.scheme() != "https"
            || origin.host_str().is_none()
            || !origin.username().is_empty()
            || origin.password().is_some()
            || origin.query().is_some()
            || origin.fragment().is_some()
            || origin.path() != "/"
            || origin.port() == Some(0)
        {
            return Err(
                "OPNsense needs an HTTPS origin without credentials, path, query or fragment.",
            );
        }
        if config.key.trim().is_empty()
            || config.secret.trim().is_empty()
            || config.key.contains(':')
        {
            return Err("Check the OPNsense API credentials.");
        }
        let mut builder = Client::builder()
            .https_only(!config.allow_http)
            .no_proxy()
            .retry(reqwest::retry::never())
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(12));
        if config.lan_only && !config.allow_http {
            connection::check_origin(&origin, &config.url)?;
            builder = builder.dns_resolver(Arc::new(connection::LanResolver));
        }
        if let Some(pem) = &config.ca_pem {
            builder = builder.add_root_certificate(connection::certificate(pem)?);
        }
        if let Some(path) = &config.ca_cert {
            let pem = fs::read(path).map_err(|_| "Cannot read the OPNsense CA certificate.")?;
            builder = builder.add_root_certificate(
                reqwest::Certificate::from_pem(&pem)
                    .map_err(|_| "Invalid OPNsense CA certificate.")?,
            );
        }
        let http = builder
            .build()
            .map_err(|_| "Cannot initialize the OPNsense client.")?;
        Ok(Self {
            origin,
            config,
            http,
        })
    }

    async fn request(&self, path: &'static str, write: bool) -> Result<Value, Error> {
        // Recheck the operator pin immediately before sending credentials, including
        // on pooled connections. All upstream changes require verified HTTPS.
        if self.origin.scheme() == "http"
            && (write || !connection::http_allowed(&self.config, &self.origin))
        {
            return Err(DISABLED);
        }
        let url = format!("{}api/{}", self.origin, path);
        let req = if write {
            self.http
                .post(url)
                .json(&json!({}))
                .timeout(Duration::from_secs(100))
        } else {
            self.http.get(url)
        };
        let mut response = req
            .basic_auth(&self.config.key, Some(&self.config.secret))
            .send()
            .await
            .map_err(connection::transport_error)?;
        match response.status().as_u16() {
            200..=299 => (),
            300..=399 => {
                return Err((
                    StatusCode::BAD_GATEWAY,
                    "The firewall returned a redirect. Enter its final HTTPS address and Web GUI port. Hostable will not forward credentials to another address.",
                ));
            }
            404 | 405 => {
                return Err((
                    StatusCode::BAD_GATEWAY,
                    "The server answered but the OPNsense API route is unavailable. Check the Web GUI address, port and firewall version.",
                ));
            }
            401 | 403 => {
                return Err((
                    StatusCode::BAD_GATEWAY,
                    "OPNsense denied access. Check the API key and account privileges.",
                ));
            }
            _ => return Err(INVALID),
        }
        let web_page = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| {
                v.split(';')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .eq_ignore_ascii_case("text/html")
            });
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(connection::transport_error)?
        {
            if bytes.len() + chunk.len() > 4 * 1024 * 1024 {
                return Err(INVALID);
            }
            bytes.extend_from_slice(&chunk);
        }
        let body: Value = serde_json::from_slice(&bytes).map_err(|_| {
            if web_page {
                (StatusCode::BAD_GATEWAY,
                    "The HTTPS server returned a web page instead of OPNsense API data. Check the Web GUI address and whether a proxy is intercepting API requests.")
            } else {
                INVALID
            }
        })?;
        if !body.is_object() {
            return Err(INVALID);
        }
        Ok(body)
    }

    async fn busy(&self) -> Result<bool, Error> {
        match self.request(RUNNING, false).await?["status"].as_str() {
            Some("ready") => Ok(false),
            Some("busy") => Ok(true),
            _ => Err(INVALID),
        }
    }
}

fn field(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(|s| s.chars().take(160).collect())
        .or_else(|| value.is_number().then(|| value.to_string()))
}

async fn dashboard(_: RequireAuth, Extension(service): Shared) -> Reply {
    let Some(api) = service.configured().await? else {
        return Ok(Json(
            json!({"configured":false,"http_origin":connection::http_origin()}),
        ));
    };
    readings(&api, false).await
}

async fn readings(api: &Appliance, verify: bool) -> Reply {
    let (info, time, resources, gateways, firmware) = tokio::join!(
        api.request("diagnostics/system/system_information", false),
        api.request("diagnostics/system/system_time", false),
        api.request("diagnostics/system/system_resources", false),
        api.request("routes/gateway/status", false),
        api.request(STATUS, false)
    );
    // Preserve the specific failure on a saved connection if every reading failed
    // for the same reason. Otherwise keep rendering any available sections.
    if let Err(problem) = &info {
        if [&time, &resources, &gateways, &firmware]
            .iter()
            .all(|r| r.as_ref().err() == Some(problem))
        {
            return Err(*problem);
        }
    }
    // During setup, verify a firewall-specific response. Never return an upstream error body.
    if verify {
        let valid_system = info
            .as_ref()
            .ok()
            .and_then(|v| v["name"].as_str())
            .is_some_and(|n| !n.trim().is_empty());
        let valid_version = firmware
            .as_ref()
            .ok()
            .and_then(|v| v["product"]["product_version"].as_str())
            .is_some_and(|v| !v.is_empty());
        if !valid_system && !valid_version {
            if let (Err(error), Err(_)) = (&info, &firmware) {
                return Err(*error);
            }
            return Err((
                StatusCode::BAD_GATEWAY,
                "No OPNsense system name or firmware version. Check dashboard privileges and the firewall URL.",
            ));
        }
        if api.config.allow_updates {
            if !valid_version {
                return Err((
                    StatusCode::BAD_GATEWAY,
                    "Firmware status is unavailable. Check firmware access or disable installation.",
                ));
            }
            if api.busy().await? {
                return Err(BUSY);
            }
        }
    }
    let mut missing = Vec::new();
    let mut section = |name: &'static str, response: Result<Value, Error>, key: &str| match response
    {
        Ok(v) if !v[key].is_null() => v,
        _ => {
            missing.push(name);
            Value::Null
        }
    };
    let system = section("system information", info, "name");
    let clock = section("uptime and load", time, "uptime");
    let ram = section("memory", resources, "memory");
    let gw = section("gateways", gateways, "items");
    let fw = section("firmware", firmware, "product");
    if missing.len() == 5 {
        return Err((
            StatusCode::BAD_GATEWAY,
            "Cannot read OPNsense. Check the HTTPS origin, trusted CA, API key and privileges.",
        ));
    }
    let items:Vec<_>=gw["items"].as_array().into_iter().flatten().map(|g|json!({
        "name":field(&g["name"]),"address":field(&g["gateway"]).or_else(||field(&g["address"])),
        "state":field(&g["status_translated"]).or_else(||field(&g["status"])),
        "delay":field(&g["delay"]), "loss":field(&g["loss"])
    })).collect();
    Ok(Json(json!({
        "configured":true,"origin":api.origin.as_str(),"name":field(&system["name"]),
        "allow_updates":api.config.allow_updates,
        "allow_http":api.config.allow_http,"http_origin":connection::http_origin(),
        "version":field(&fw["product"]["product_version"]).or_else(||field(&system["versions"][0])),
        "uptime":field(&clock["uptime"]),"load":field(&clock["loadavg"]),
        "used":field(&ram["memory"]["used"]),"total":field(&ram["memory"]["total"]),
        "gateways":items,"missing":missing,"firmware":field(&fw["status"]),"at":runtime::now()
    })))
}

// Include the exact package set and reboot flag in the one-use approval.
fn snapshot(raw: &Value) -> Result<Value, Error> {
    let version = field(&raw["product"]["product_version"]);
    let state = match raw["status"].as_str() {
        Some("update") => "update",
        Some("upgrade") => "upgrade",
        Some("none")
            if raw["product"]["product_check"].is_null() && raw.get("all_packages").is_none() =>
        {
            "unchecked"
        }
        Some("none") => "none",
        Some("error") => {
            return Err((
                StatusCode::BAD_GATEWAY,
                "OPNsense reported a firmware error. Inspect its firmware page and mirror settings.",
            ));
        }
        _ => return Err(INVALID),
    };
    let packages = &raw[if state == "upgrade" {
        "all_sets"
    } else {
        "all_packages"
    }];
    let rows: Vec<&Value> = match packages {
        Value::Object(m) => m.values().collect(),
        Value::Array(a) => a.iter().collect(),
        _ => Vec::new(),
    };
    let packages:Vec<_>=rows.iter().map(|p|json!({"name":field(&p["name"]),"old":field(&p["old"]),"new":field(&p["new"]),"reason":field(&p["reason"]),"repository":field(&p["repository"])})).collect();
    let target = packages
        .iter()
        .find(|p| p["name"] == raw["product_target"] || p["name"] == "opnsense")
        .and_then(|p| field(&p["new"]));
    let reboot =
        match (field(&raw["status_reboot"]).or_else(|| field(&raw["needs_reboot"]))).as_deref() {
            Some("1") => Some(true),
            Some("0") => Some(false),
            _ => None,
        };
    if state == "update"
        && (version.is_none()
            || packages.is_empty()
            || packages.iter().any(|p| p["name"].is_null()))
    {
        return Err(INVALID);
    }
    Ok(
        json!({"state":state,"version":version,"target":target,"packages":packages,
        "reboot":reboot,"download":field(&raw["download_size"])}),
    )
}

fn present(api: &Appliance, op: &Firmware, details: Value, phase: &str) -> Json<Value> {
    let valid = op.review.as_ref().filter(|r| {
        r.created.elapsed() < Duration::from_secs(600) && r.snapshot == details && phase == "idle"
    });
    Json(
        json!({"configured":true,"origin":api.origin.as_str(),"allow_updates":api.config.allow_updates,
        "allow_http":api.config.allow_http,"checked_at":op.checked_at,"phase":phase,"details":details,"review":valid.map(|r|&r.id)}),
    )
}

async fn firmware(_: RequireAuth, Extension(service): Shared) -> Reply {
    let mut op = service.firmware.try_lock().map_err(|_| BUSY)?;
    let Some(api) = service.configured().await? else {
        return Ok(Json(json!({"configured":false})));
    };
    if api.config.allow_http {
        return Ok(present(&api, &op, Value::Null, "idle"));
    }
    let busy = api.busy().await?;
    if busy || op.submitted.is_some() {
        op.review = None;
        let progress = api.request("core/firmware/upgradestatus", false).await?;
        let phase = match progress["status"].as_str() {
            _ if !busy
                && op
                    .submitted
                    .is_some_and(|t| t.elapsed() > Duration::from_secs(180)) =>
            {
                "unknown"
            }
            Some("reboot") => "reboot",
            _ if busy => "running",
            _ if op
                .submitted
                .is_some_and(|t| t.elapsed() < Duration::from_secs(6)) =>
            {
                "starting"
            }
            Some("running") => "running",
            Some("done") => "finished",
            _ => "unknown",
        };
        if matches!(phase, "finished" | "unknown") {
            op.submitted = None;
        }
        return Ok(present(&api, &op, Value::Null, phase));
    }
    let details = snapshot(&api.request(STATUS, false).await?)?;
    if op.review.as_ref().is_some_and(|r| r.snapshot != details) {
        op.review = None;
    }
    Ok(present(&api, &op, details, "idle"))
}

async fn check(_: RequireAuth, Extension(service): Shared) -> Reply {
    let mut op = service.firmware.try_lock().map_err(|_| BUSY)?;
    let api = service.required().await?;
    if api.config.allow_http {
        return Err(DISABLED);
    }
    if op.submitted.is_some() || api.busy().await? {
        return Err(BUSY);
    }
    op.review = None;
    // POST status performs OPNsense's synchronous probe. GET reads its cached result.
    let details = snapshot(&api.request(STATUS, true).await?)?;
    op.checked_at = Some(runtime::now());
    if details["state"] == "update" && api.config.allow_updates {
        op.review = Some(Review {
            id: runtime::id("opn"),
            created: Instant::now(),
            snapshot: details.clone(),
        });
    }
    Ok(present(&api, &op, details, "idle"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    review: String,
    confirmation: String,
}

async fn install(
    _: RequireAuth,
    Extension(service): Shared,
    Json(approval): Json<Approval>,
) -> Reply {
    let mut op = service.firmware.try_lock().map_err(|_| BUSY)?;
    let api = service.required().await?;
    if api.config.allow_http || !api.config.allow_updates {
        return Err(DISABLED);
    }
    if approval.confirmation != "UPDATE" {
        return Err((StatusCode::BAD_REQUEST, "Type UPDATE to confirm."));
    }
    if op.submitted.is_some() {
        return Err(BUSY);
    }
    let review = op
        .review
        .as_ref()
        .filter(|r| r.id == approval.review && r.created.elapsed() < Duration::from_secs(600))
        .ok_or(STALE)?;
    if api.busy().await? {
        return Err(BUSY);
    }
    let current = snapshot(&api.request(STATUS, false).await?)?;
    if current["state"] != "update" || current != review.snapshot {
        op.review = None;
        return Err(STALE);
    }
    op.review = None;
    op.submitted = Some(Instant::now());
    tracing::info!("Submitting manually confirmed OPNsense firmware update");
    let result = api
        .request("core/firmware/update", true)
        .await
        .map_err(|_| {
            (
                StatusCode::BAD_GATEWAY,
                "Update submission uncertain. Inspect OPNsense before trying again.",
            )
        })?;
    if result["status"] != "ok" {
        op.submitted = None;
        return Err((
            StatusCode::BAD_GATEWAY,
            "OPNsense did not accept the firmware update.",
        ));
    }
    Ok(present(&api, &op, Value::Null, "starting"))
}

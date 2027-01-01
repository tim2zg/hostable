use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{env, io::Read, net::IpAddr, sync::Arc};
use tokio::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecureWebRoute {
    pub domain: String,
    pub target_ip: String,
    pub target_port: u16,
    pub service_name: String,
    pub vmid: u32,
    #[serde(default = "default_mode")]
    pub mode: String,
    pub created_at: Option<String>,
}

fn default_mode() -> String {
    "https".to_string()
}

pub fn valid_domain(domain: &str) -> bool {
    !domain.is_empty()
        && domain.len() <= 253
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

#[derive(Serialize)]
pub struct SecureWebStatus {
    configured: bool,
    connected: bool,
    gateway_url: String,
    active_routes: usize,
    e2ee_mode: &'static str,
    routes_source: &'static str,
    routes: Vec<SecureWebRoute>,
    problem: Option<String>,
}

#[derive(Debug)]
pub(crate) struct GatewayError(StatusCode, String);

impl From<String> for GatewayError {
    fn from(error: String) -> Self {
        tracing::error!(%error, "Gateway metadata operation failed");
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Hostable could not save or read gateway metadata. Check the manager logs.".into(),
        )
    }
}

impl From<GatewayError> for String {
    fn from(error: GatewayError) -> Self {
        error.1
    }
}

impl IntoResponse for GatewayError {
    fn into_response(self) -> axum::response::Response {
        (self.0, Json(json!({"status": "error", "error": self.1}))).into_response()
    }
}

fn endpoint(raw: &str) -> Result<reqwest::Url, &'static str> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(
            "Set SECUREWEB_GATEWAY_URL to the gateway management endpoint and restart Hostable.",
        );
    }
    let url = reqwest::Url::parse(raw).map_err(|_| "Invalid SECUREWEB_GATEWAY_URL.")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("Use an HTTP(S) gateway URL without credentials, query, or fragment.");
    }
    if url.scheme() == "http" && !is_loopback(&url) {
        return Err(
            "Use HTTPS for a remote gateway or loopback HTTP for a gateway on this manager.",
        );
    }
    Ok(url)
}

fn token_file(path: &std::path::Path) -> Result<String, &'static str> {
    let file = std::fs::File::open(path).map_err(
        |_| "Cannot open SECUREWEB_GATEWAY_TOKEN_FILE. Check the manager service account's access.",
    )?;
    let meta = file
        .metadata()
        .map_err(|_| "Cannot inspect SECUREWEB_GATEWAY_TOKEN_FILE.")?;
    if !meta.is_file() {
        return Err("SECUREWEB_GATEWAY_TOKEN_FILE must be a regular file.");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err("Restrict SECUREWEB_GATEWAY_TOKEN_FILE to its owner (chmod 600).");
        }
    }
    let mut token = String::new();
    file.take(16 * 1024 + 1)
        .read_to_string(&mut token)
        .map_err(|_| "Cannot read SECUREWEB_GATEWAY_TOKEN_FILE as text.")?;
    if token.len() > 16 * 1024 || token.trim().is_empty() {
        return Err("SECUREWEB_GATEWAY_TOKEN_FILE is empty or too large.");
    }
    Ok(token.trim_end_matches(['\n', '\r']).to_owned())
}

fn is_loopback(url: &reqwest::Url) -> bool {
    let host = url.host_str().unwrap_or("").trim_matches(['[', ']']);
    host == "localhost" || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn validate_token(token: String) -> Result<String, &'static str> {
    if token.is_empty() {
        return Ok(token);
    }
    if !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("The configured gateway token must contain a single printable bearer value.");
    }
    Ok(token)
}

impl SecureWebRoute {
    fn validate(&self) -> Result<(), &'static str> {
        if !valid_domain(&self.domain) {
            return Err("Enter a valid DNS name for the route.");
        }
        if self.target_ip.parse::<IpAddr>().is_err() || self.target_port == 0 {
            return Err("Enter a target IP address and port between 1 and 65535.");
        }
        if !(100..=999999999).contains(&self.vmid) {
            return Err("Enter a VMID between 100 and 999999999.");
        }
        if self.service_name.trim().is_empty()
            || self.service_name.len() > 128
            || self.service_name.chars().any(char::is_control)
        {
            return Err("Enter a service name of 1 to 128 bytes without control characters.");
        }
        if self.mode != "https" {
            return Err("The supported ingress mode is https.");
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct SecureWebClient {
    configured: bool,
    gateway_url: String,
    token: Result<String, &'static str>,
    client: reqwest::Client,
    db: Arc<crate::db::DbBackend>,
    // Keep the last confirmed inventory ordered with respect to local route changes.
    inventory_lock: Arc<Mutex<()>>,
    cache_key: String,
}

impl SecureWebClient {
    pub fn new(db: Arc<crate::db::DbBackend>) -> Self {
        let raw = env::var("SECUREWEB_GATEWAY_URL").unwrap_or_default();
        let url = endpoint(&raw);
        let token = url.as_ref().map_err(|e| *e).and_then(|_| {
            let token =
                match env::var_os("SECUREWEB_GATEWAY_TOKEN_FILE").filter(|path| !path.is_empty()) {
                    Some(path) => token_file(std::path::Path::new(&path))?,
                    None => env::var("SECUREWEB_GATEWAY_TOKEN").unwrap_or_default(),
                };
            validate_token(token)
        });
        let mut client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(8));
        if url.as_ref().is_ok_and(is_loopback) {
            client = client.no_proxy();
        }
        if let Some(path) = env::var_os("SECUREWEB_GATEWAY_CA_CERT").filter(|p| !p.is_empty()) {
            match std::fs::read(path)
                .map_err(|_| ())
                .and_then(|pem| reqwest::Certificate::from_pem(&pem).map_err(|_| ()))
            {
                Ok(cert) => client = client.add_root_certificate(cert),
                Err(_) => tracing::error!("Invalid SECUREWEB_GATEWAY_CA_CERT"),
            }
        }
        let gateway_url = url
            .map(|u| u.as_str().trim_end_matches('/').to_owned())
            .unwrap_or_default();
        let cache_key = hex::encode(Sha256::digest(gateway_url.as_bytes()));
        Self {
            configured: !raw.trim().is_empty(),
            gateway_url,
            token,
            db,
            cache_key,
            client: client.build().expect("Gateway HTTP client"),
            inventory_lock: Arc::new(Mutex::new(())),
        }
    }

    fn request(
        &self,
        method: reqwest::Method,
        path: &str,
    ) -> Result<reqwest::RequestBuilder, GatewayError> {
        let token = self
            .token
            .as_ref()
            .map_err(|error| GatewayError(StatusCode::SERVICE_UNAVAILABLE, (*error).into()))?;
        let request = self
            .client
            .request(method, format!("{}{path}", self.gateway_url));
        Ok(if token.is_empty() {
            request
        } else {
            request.bearer_auth(token)
        })
    }

    async fn send(request: reqwest::RequestBuilder) -> Result<reqwest::Response, GatewayError> {
        let res = request.send().await.map_err(|_| GatewayError(StatusCode::BAD_GATEWAY,
            "Cannot reach the gateway. Check the management URL, TLS trust and whether SecureWeb is running.".into()))?;
        let status = res.status();
        if status.is_success() {
            return Ok(res);
        }
        let (code, message) = match status {
            StatusCode::UNAUTHORIZED => (
                StatusCode::BAD_GATEWAY,
                "Gateway authentication failed. Check SECUREWEB_GATEWAY_TOKEN_FILE and the token configured on SecureWeb.",
            ),
            StatusCode::FORBIDDEN => (
                StatusCode::FORBIDDEN,
                "The gateway denied the operation. Check its token permissions and that the guest IP belongs to SECUREWEB_HOSTABLE_ALLOWED_TARGETS.",
            ),
            StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => (
                StatusCode::BAD_REQUEST,
                "The gateway rejected the request. Use an unreserved DNS hostname with a domain suffix and check the VMID, target and port.",
            ),
            StatusCode::CONFLICT => (
                StatusCode::CONFLICT,
                "The gateway reports that this hostname is already in use.",
            ),
            StatusCode::NOT_FOUND => (
                StatusCode::BAD_GATEWAY,
                "The gateway endpoint was not found. Check the management URL and its /api routes.",
            ),
            _ if status.is_redirection() => (
                StatusCode::BAD_GATEWAY,
                "The gateway redirected the request. Use its final management URL.",
            ),
            _ => (
                StatusCode::BAD_GATEWAY,
                "The gateway could not complete the request. Check its service logs.",
            ),
        };
        Err(GatewayError(
            code,
            format!("{message} (HTTP {})", status.as_u16()),
        ))
    }

    async fn remote_routes(&self) -> Result<Vec<SecureWebRoute>, GatewayError> {
        Self::send(self.request(reqwest::Method::GET, "/api/routes")?).await?
            .json().await.map_err(|_| GatewayError(StatusCode::BAD_GATEWAY, "The gateway returned an invalid route list. Check its management URL and API version.".into()))
    }

    pub async fn check_new_domain(&self, domain: &str) -> Result<(), String> {
        if self
            .confirmed_routes()
            .await?
            .iter()
            .any(|route| route.domain.eq_ignore_ascii_case(domain))
        {
            return Err(format!(
                "The gateway already has a route for {domain}. Choose another domain or review the existing route."
            ));
        }
        Ok(())
    }

    async fn confirmed_routes(&self) -> Result<Vec<SecureWebRoute>, GatewayError> {
        let health = self.request(reqwest::Method::GET, "/api/health")?;
        let (_, routes) = tokio::try_join!(Self::send(health), self.remote_routes())?;
        Ok(routes)
    }

    async fn cached_routes(&self) -> Result<Option<Vec<SecureWebRoute>>, GatewayError> {
        if let Some(value) = self
            .db
            .get_record("gateway_inventory", &self.cache_key)
            .await?
        {
            return Ok(Some(
                serde_json::from_value(value).map_err(|e| e.to_string())?,
            ));
        }
        // Managers upgraded from the per-domain cache can still display their previous confirmations.
        let old = self.db.list_records("gateway_route").await?;
        if old.is_empty() {
            return Ok(None);
        }
        Ok(Some(
            old.into_iter()
                .map(serde_json::from_value)
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?,
        ))
    }

    async fn save_routes(&self, routes: &[SecureWebRoute]) -> Result<(), GatewayError> {
        let value = json!(routes);
        if self
            .db
            .get_record("gateway_inventory", &self.cache_key)
            .await?
            .as_ref()
            != Some(&value)
        {
            self.db
                .put_record("gateway_inventory", &self.cache_key, &value)
                .await?;
        }
        Ok(())
    }

    async fn inventory(&self, check_health: bool) -> SecureWebStatus {
        let _guard = self.inventory_lock.lock().await;
        let remote = if check_health {
            self.confirmed_routes().await
        } else {
            self.remote_routes().await
        };
        let (routes, routes_source, problem) = match remote {
            Ok(routes) => {
                let problem = self.save_routes(&routes).await.err().map(|e| e.1);
                (routes, "live", problem)
            }
            Err(error) => match self.cached_routes().await {
                Ok(Some(routes)) => (routes, "cached", Some(error.1)),
                Ok(None) => (Vec::new(), "unavailable", Some(error.1)),
                Err(cache_error) => (
                    Vec::new(),
                    "unavailable",
                    Some(format!("{} {}", error.1, cache_error.1)),
                ),
            },
        };
        let connected = routes_source == "live";
        SecureWebStatus {
            configured: self.configured,
            connected,
            gateway_url: self.gateway_url.clone(),
            active_routes: if connected { routes.len() } else { 0 },
            e2ee_mode: "Public HTTPS is managed by the gateway's TLS endpoint.",
            routes,
            routes_source,
            problem,
        }
    }

    pub(crate) async fn register_route(&self, route: SecureWebRoute) -> Result<(), GatewayError> {
        self.write_route(route, false).await
    }

    pub(crate) async fn create_route(&self, route: SecureWebRoute) -> Result<(), GatewayError> {
        self.write_route(route, true).await
    }

    pub(crate) async fn recover_route(&self, route: SecureWebRoute) -> Result<(), GatewayError> {
        {
            let _guard = self.inventory_lock.lock().await;
            let live = self.confirmed_routes().await?;
            if let Some(existing) = live
                .iter()
                .find(|item| item.domain.eq_ignore_ascii_case(&route.domain))
            {
                // The previous attempt may have reached the gateway just before the manager restarted.
                if existing.vmid == route.vmid
                    && existing.service_name == route.service_name
                    && existing.target_ip.parse::<IpAddr>().ok()
                        == route.target_ip.parse::<IpAddr>().ok()
                    && existing.target_port == route.target_port
                    && existing.mode == route.mode
                {
                    return self.save_routes(&live).await;
                }
                return Err(GatewayError(StatusCode::CONFLICT,
                    "This hostname now points to a different service. Review the gateway route before recovering the deployment.".into()));
            }
        }
        self.create_route(route).await
    }

    async fn write_route(
        &self,
        mut route: SecureWebRoute,
        create_only: bool,
    ) -> Result<(), GatewayError> {
        route
            .validate()
            .map_err(|e| GatewayError(StatusCode::BAD_REQUEST, e.into()))?;
        route.domain.make_ascii_lowercase();
        let mut request = self
            .request(reqwest::Method::POST, "/api/routes")?
            .json(&route);
        if create_only {
            request = request.header("x-hostable-create-only", "true");
        }
        let _guard = self.inventory_lock.lock().await;
        // Long DNS names exceed the platform metadata's 128-character record key.
        let key = route_key(&route.domain);
        self.db
            .put_record("gateway_desired", &key, &json!(route))
            .await?;
        Self::send(request).await?;
        let mut routes = self.cached_routes().await?.unwrap_or_default();
        routes.retain(|r| !r.domain.eq_ignore_ascii_case(&route.domain));
        routes.push(route);
        self.save_routes(&routes).await
    }

    async fn remove_route(&self, domain: &str) -> Result<(), GatewayError> {
        if !valid_domain(domain) {
            return Err(GatewayError(
                StatusCode::BAD_REQUEST,
                "Enter a valid DNS name for the route.".into(),
            ));
        }
        let domain = domain.to_ascii_lowercase();
        let _guard = self.inventory_lock.lock().await;
        Self::send(self.request(reqwest::Method::DELETE, &format!("/api/routes/{domain}"))?)
            .await?;
        let mut routes = self.cached_routes().await?.unwrap_or_default();
        routes.retain(|r| !r.domain.eq_ignore_ascii_case(&domain));
        self.save_routes(&routes).await?;
        self.db
            .delete_record("gateway_desired", &route_key(&domain))
            .await?;
        Ok(())
    }
}

fn route_key(domain: &str) -> String {
    if domain.len() <= 128 {
        domain.to_owned()
    } else {
        format!("#{}", hex::encode(Sha256::digest(domain.as_bytes())))
    }
}

pub async fn get_status(
    _auth: crate::RequireAuth,
    State(state): State<Arc<crate::AppState>>,
) -> impl IntoResponse {
    Json(state.secureweb.inventory(true).await)
}

pub async fn get_routes(
    _auth: crate::RequireAuth,
    State(state): State<Arc<crate::AppState>>,
) -> impl IntoResponse {
    let inventory = state.secureweb.inventory(false).await;
    (
        [("x-hostable-routes-source", inventory.routes_source)],
        Json(inventory.routes),
    )
}

pub async fn add_route(
    _auth: crate::RequireAuth,
    State(state): State<Arc<crate::AppState>>,
    headers: HeaderMap,
    Json(payload): Json<SecureWebRoute>,
) -> impl IntoResponse {
    // New hostnames must stay create-only even if another operator registered
    // one since the list loaded. Existing API callers and edits still upsert.
    let result = match headers.get("x-hostable-create-only") {
        None => state.secureweb.register_route(payload).await,
        Some(value) if value == "true" => state.secureweb.create_route(payload).await,
        Some(_) => Err(GatewayError(
            StatusCode::BAD_REQUEST,
            "Set X-Hostable-Create-Only to true or omit the header.".into(),
        )),
    };
    result.map(|()| Json(json!({"status": "ok"})))
}

pub async fn delete_route(
    _auth: crate::RequireAuth,
    State(state): State<Arc<crate::AppState>>,
    Path(domain): Path<String>,
) -> impl IntoResponse {
    state
        .secureweb
        .remove_route(&domain)
        .await
        .map(|()| Json(json!({"status": "ok"})))
}

#[cfg(test)]
mod tests {
    use super::{endpoint, route_key, valid_domain, validate_token};

    #[test]
    fn gateway_credentials_stay_on_a_trusted_endpoint() {
        for raw in [
            "ftp://gw",
            "https://token@ext",
            "https://gw/path?token=x",
            "https://gw/#secret",
        ] {
            assert!(endpoint(raw).is_err());
        }
        assert!(endpoint("http://gw.example.org").is_err());
        for raw in [
            "https://gw.example.org",
            "http://127.0.0.1:4181",
            "http://[::1]:4181",
            "http://localhost:4181",
        ] {
            assert!(endpoint(raw).is_ok());
        }
        assert!(validate_token("two\nlines".into()).is_err());
    }

    #[test]
    fn metadata_accepts_long_dns_names() {
        let domain = vec!["a".repeat(63); 3].join(".");
        assert!(valid_domain(&domain));
        assert!(route_key(&domain).len() <= 128);
        assert_ne!(route_key(&domain), route_key(&format!("x.{domain}")));
    }

    #[test]
    fn test_domain_validation() {
        assert!(valid_domain("app.example.com"));
        assert!(valid_domain("localhost"));
        assert!(valid_domain("a-b.c"));
        assert!(!valid_domain(""));
        assert!(!valid_domain("."));
        assert!(!valid_domain(".."));
        assert!(!valid_domain("bad/../domain"));
        assert!(!valid_domain("bad?domain"));
        assert!(!valid_domain("a..b"));
        assert!(!valid_domain(".lead.example"));
        assert!(!valid_domain("trail.example."));
        assert!(!valid_domain("-dash.example"));
        assert!(!valid_domain("under_score.example"));
        assert!(!valid_domain(&format!("{}.example", "x".repeat(64))));
    }
}

use super::*;
use axum::extract::rejection::JsonRejection;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::net::IpAddr;

const BAD_INPUT: Error = (
    StatusCode::BAD_REQUEST,
    "Check the URL, API key, secret and optional public CA certificate.",
);
const PRIVATE_ONLY: &str =
    "Use a private LAN address or a hostname resolving only to private LAN addresses.";
const SAVE_FAILED: Error = (
    StatusCode::INTERNAL_SERVER_ERROR,
    "Cannot save the firewall connection. Check the manager data directory permissions.",
);

// Deliberately separate the browser input from the legacy trusted on-disk format.
// An API caller cannot supply a manager file path or reuse saved credentials at a new URL.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Draft {
    url: String,
    key: String,
    secret: String,
    ca_pem: Option<String>,
    #[serde(default)]
    allow_updates: bool,
    replace: bool,
}
type Input = Result<Json<Draft>, JsonRejection>;

fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private(),
        IpAddr::V6(v6) => v6.is_unique_local(),
    }
}

// Enforce the address policy on the actual connection, including after DNS changes.
// reqwest bypasses its resolver for IP literals, which are checked separately.
pub(super) struct LanResolver;
impl Resolve for LanResolver {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let addrs: Vec<_> = tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            if addrs.is_empty() || !addrs.iter().all(|a| private(a.ip())) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    PRIVATE_ONLY,
                )
                .into());
            }
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

pub(super) fn check_origin(origin: &Url, raw: &str) -> Result<(), &'static str> {
    let address = raw.strip_prefix("https://").unwrap_or("");
    let authority = address.strip_suffix('/').unwrap_or(address);
    if authority.is_empty()
        || authority.contains(['/', '\\', '@', '%', '?', '#'])
        || authority.ends_with(':')
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
        || raw.len() > 2048
    {
        return Err("Enter just the HTTPS firewall address, with an optional port.");
    }
    let host = origin
        .host_str()
        .ok_or(PRIVATE_ONLY)?
        .trim_matches(['[', ']']);
    if let Ok(ip) = host.parse::<IpAddr>() {
        if !private(ip) {
            return Err(PRIVATE_ONLY);
        }
    } else if host.trim_end_matches('.').eq_ignore_ascii_case("localhost") {
        return Err(PRIVATE_ONLY);
    }
    Ok(())
}

pub(super) fn certificate(pem: &str) -> Result<reqwest::Certificate, &'static str> {
    const INVALID_PEM: &str =
        "Provide one public CA certificate in PEM format, without a private key.";
    let body = pem
        .trim()
        .strip_prefix("-----BEGIN CERTIFICATE-----")
        .and_then(|s| s.strip_suffix("-----END CERTIFICATE-----"))
        .ok_or(INVALID_PEM)?;
    if pem.len() > 32768
        || body.trim().is_empty()
        || !body.bytes().all(|c| {
            c.is_ascii_alphanumeric() || c.is_ascii_whitespace() || matches!(c, b'+' | b'/' | b'=')
        })
    {
        return Err(INVALID_PEM);
    }
    reqwest::Certificate::from_pem(pem.as_bytes()).map_err(|_| INVALID_PEM)
}

fn candidate(draft: Draft) -> Result<Appliance, Error> {
    for value in [&draft.key, &draft.secret] {
        if value.is_empty() || value.len() > 1024 || !value.bytes().all(|c| c.is_ascii_graphic()) {
            return Err(BAD_INPUT);
        }
    }
    let config = Config {
        url: draft.url,
        key: draft.key,
        secret: draft.secret,
        ca_cert: None,
        ca_pem: draft.ca_pem.filter(|c| !c.trim().is_empty()),
        lan_only: true,
        allow_updates: draft.allow_updates,
    };
    Appliance::build(config).map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn test(_: RequireAuth, Extension(service): Shared, input: Input) -> Reply {
    connect(&service, input, false).await
}
pub(super) async fn save(_: RequireAuth, Extension(service): Shared, input: Input) -> Reply {
    connect(&service, input, true).await
}

async fn connect(service: &Integration, input: Input, persist: bool) -> Reply {
    let Json(draft) = input.map_err(|_| BAD_INPUT)?;
    let _guard = service.setup.try_lock().map_err(|_| {
        (
            StatusCode::CONFLICT,
            "Another connection check is in progress.",
        )
    })?;
    let replace = draft.replace;
    let api = candidate(draft)?;
    let path = runtime::data_dir().join("opnsense.json");
    let check_existing = || -> Result<(), Error> {
        let exists = match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => true,
            Ok(_) => return Err(SAVE_FAILED),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => return Err(SAVE_FAILED),
        };
        if exists != replace {
            return Err((
                StatusCode::CONFLICT,
                "The firewall connection has changed. Refresh and review it before saving.",
            ));
        }
        Ok(())
    };
    check_existing()?;
    // Both routes make fresh GET requests. No credentials are stored by a test.
    let result = readings(&api, true).await?;
    if persist {
        let mut state = service.firmware.try_lock().map_err(|_| BUSY)?;
        if state.submitted.is_some() {
            return Err(BUSY);
        }
        let mut current = service.appliance.write().await;
        check_existing()?;
        let bytes = serde_json::to_vec(&api.config).map_err(|_| SAVE_FAILED)?;
        runtime::write_secret(&path, &bytes).map_err(|_| SAVE_FAILED)?;
        *current = Ok(Some(Arc::new(api)));
        *state = Firmware::default();
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn setup_is_limited_to_private_lan_origins() {
        for value in [
            "https://192.168.10.1/",
            "https://fw.lan:443",
            "https://[fd00::1234]:8443",
        ] {
            assert!(check_origin(&Url::parse(value).unwrap(), value).is_ok());
        }
        for value in [
            "https://127.1",
            "https://[::1]",
            "https://[::ffff:10.1.2.3]",
            "https://169.254.169.254",
            "https://8.8.8.8",
            "https://fw.lan/../",
            "https://@fw.lan",
            "https://localhost.",
            "https://fw.lan?",
            "https://fw.lan#",
        ] {
            assert!(check_origin(&Url::parse(value).unwrap(), value).is_err());
        }
    }
}

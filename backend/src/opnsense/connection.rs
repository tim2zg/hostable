use super::*;
use axum::extract::rejection::JsonRejection;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::{error::Error as StdError, fmt, io, net::IpAddr};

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

#[derive(Debug)]
struct ResolutionError(&'static str);

impl fmt::Display for ResolutionError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.0)
    }
}
impl StdError for ResolutionError {}

const DNS_FAILED: &str = "Hostable could not resolve the firewall hostname. Check LAN DNS on the manager and use a name listed on the firewall certificate.";
const DNS_TIMEOUT: &str =
    "The DNS lookup timed out. Check whether Hostable can reach its LAN DNS server.";
const UNTRUSTED: &str = "The firewall answered, but Hostable does not trust its certificate issuer. Add the verified public issuer PEM under Private CA certificate. For a self-signed certificate, verify its fingerprint before trusting it.";
const NAME_MISMATCH: &str = "The firewall certificate does not match the URL. Use a LAN hostname or IP listed in the certificate's Subject Alternative Names, or reissue the Web GUI certificate.";
const TIMEOUT: &str = "The OPNsense request timed out. Check the route from Hostable to the Web GUI, its HTTPS port and the firewall rules for this manager.";

// Only static messages reach the browser. A raw TLS or HTTP error can contain
// private certificate details, request URLs or other transport metadata.
fn diagnostic(mut cause: &(dyn StdError + 'static)) -> Option<&'static str> {
    use io::ErrorKind;
    use rustls::CertificateError as Cert;

    loop {
        if let Some(err) = cause.downcast_ref::<ResolutionError>() {
            return Some(err.0);
        }
        if let Some(err) = cause.downcast_ref::<rustls::Error>() {
            return Some(match err {
                rustls::Error::InvalidCertificate(certificate) => match certificate {
                    Cert::UnknownIssuer => UNTRUSTED,
                    Cert::NotValidForName | Cert::NotValidForNameContext { .. } => NAME_MISMATCH,
                    Cert::Expired | Cert::ExpiredContext { .. } => {
                        "The firewall certificate has expired. Check the manager clock and renew the Web GUI certificate."
                    }
                    Cert::NotValidYet | Cert::NotValidYetContext { .. } => {
                        "The firewall certificate is not valid yet. Check the manager clock and the certificate start date."
                    }
                    _ => {
                        "Hostable rejected the firewall certificate. Check its validity, trust chain and HTTPS server usage."
                    }
                },
                _ => {
                    "The TLS handshake failed. Check that this is the OPNsense Web GUI HTTPS port and that it supports modern TLS."
                }
            });
        }
        if let Some(err) = cause.downcast_ref::<io::Error>() {
            return match err.kind() {
                ErrorKind::ConnectionRefused => Some(
                    "The destination refused the connection. Check the OPNsense Web GUI HTTPS port and listening interfaces.",
                ),
                ErrorKind::ConnectionReset | ErrorKind::UnexpectedEof => Some(
                    "The server closed the connection. Check the HTTPS port and whether a proxy is interrupting traffic.",
                ),
                ErrorKind::NetworkUnreachable | ErrorKind::HostUnreachable => Some(
                    "The manager has no working route to the firewall. Check its gateway, VLAN and routing to the management network.",
                ),
                ErrorKind::TimedOut => Some(TIMEOUT),
                _ => {
                    // tokio-rustls wraps a rustls::Error inside io::Error. Calling
                    // io::Error::source() directly can skip that inner error.
                    cause = err.get_ref()?;
                    continue;
                }
            };
        }
        cause = cause.source()?;
    }
}

pub(super) fn transport_error(error: reqwest::Error) -> Error {
    let message = if error.is_timeout() {
        TIMEOUT
    } else {
        diagnostic(&error).unwrap_or(if error.is_connect() {
            "Hostable could not establish an HTTPS connection. Check the firewall Web GUI address, port and management network."
        } else {
            "The OPNsense response was interrupted. Check the Web GUI service and the network connection."
        })
    };
    (StatusCode::BAD_GATEWAY, message)
}

// Enforce the address policy on the actual connection, including after DNS changes.
// reqwest bypasses its resolver for IP literals, which are checked separately.
pub(super) struct LanResolver;
impl Resolve for LanResolver {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let addrs: Vec<_> = tokio::time::timeout(
                Duration::from_secs(4),
                tokio::net::lookup_host((name.as_str(), 0)),
            )
            .await
            .map_err(|_| ResolutionError(DNS_TIMEOUT))?
            .map_err(|_| ResolutionError(DNS_FAILED))?
            .collect();
            if addrs.is_empty() {
                return Err(ResolutionError(DNS_FAILED).into());
            }
            if !addrs.iter().all(|a| private(a.ip())) {
                return Err(ResolutionError(PRIVATE_ONLY).into());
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
    fn transport_diagnostics_keep_specific_causes_and_redact_details() {
        assert_eq!(diagnostic(&ResolutionError(DNS_FAILED)), Some(DNS_FAILED));
        assert_eq!(
            diagnostic(&ResolutionError(PRIVATE_ONLY)),
            Some(PRIVATE_ONLY)
        );
        assert_eq!(
            diagnostic(&io::Error::from(io::ErrorKind::TimedOut)),
            Some(TIMEOUT)
        );
        for (cert, expected) in [
            (rustls::CertificateError::UnknownIssuer, UNTRUSTED),
            (rustls::CertificateError::NotValidForName, NAME_MISMATCH),
        ] {
            let tls = rustls::Error::InvalidCertificate(cert);
            let nested = io::Error::new(io::ErrorKind::InvalidData, tls);
            assert_eq!(diagnostic(&io::Error::other(nested)), Some(expected));
        }
        assert_ne!(
            diagnostic(&io::Error::from(io::ErrorKind::HostUnreachable)),
            diagnostic(&io::Error::from(io::ErrorKind::ConnectionRefused))
        );
        let secret = rustls::Error::General("private certificate details".into());
        assert!(
            !diagnostic(&secret)
                .unwrap()
                .contains("private certificate details")
        );
    }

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

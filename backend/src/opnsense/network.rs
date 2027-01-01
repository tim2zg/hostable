//! On-demand, read-only views. Each tab performs one request with a fixed destination.
//! Project each row explicitly: interface config and alias contents can hold credentials.
use super::*;
use axum::{extract::Path, http::header, response::IntoResponse};

const ROW_LIMIT: usize = 500;

#[derive(Serialize)]
struct Listing {
    items: Vec<Value>,
    total: u64,
    truncated: bool,
    at: u64,
}

#[derive(Clone, Copy)]
enum View {
    Interfaces,
    Clients,
    Rules,
    Aliases,
    Services,
}

impl View {
    fn endpoint(self) -> &'static str {
        match self {
            // The final 1 requests statistics with the interface list, avoiding per-NIC calls.
            Self::Interfaces => "interfaces/overview/interfaces_info/1",
            Self::Clients => "diagnostics/interface/search_arp",
            Self::Rules => "firewall/filter/search_rule",
            Self::Aliases => "firewall/alias/search_item",
            Self::Services => "core/service/search",
        }
    }

    fn project(self, row: &Value) -> Value {
        match self {
            Self::Interfaces => json!({
                "name": text(row, "description").or_else(|| text(row, "identifier")),
                "device": text(row, "device").or_else(|| text(row, "name")),
                "status": text(row, "status"),
                "ipv4": address(row, "addr4", "ipv4"),
                "ipv6": address(row, "addr6", "ipv6"),
                "vlan": text(row, "vlan_tag"),
                "mac": text(row, "macaddr"),
                "rx": integer(&row["statistics"]["bytes received"]),
                "tx": integer(&row["statistics"]["bytes transmitted"])
            }),
            Self::Clients => json!({
                "ip": text(row, "ip"),
                "mac": text(row, "mac"),
                "hostname": text(row, "hostname").filter(|s| s != "?"),
                "interface": text(row, "intf_description").or_else(|| text(row, "intf")),
                "vendor": text(row, "manufacturer"),
                "expires": expiry(row)
            }),
            Self::Rules => json!({
                "action": text(row, "action"),
                "enabled": flag(&row["enabled"]),
                "interface": target(row, "interface", "interfacenot"),
                "direction": text(row, "direction"),
                "protocol": text(row, "protocol"),
                "source": target(row, "source_net", "source_not"),
                "source_port": text(row, "source_port"),
                "destination": target(row, "destination_net", "destination_not"),
                "destination_port": text(row, "destination_port"),
                "description": text(row, "description"),
                "log": flag(&row["log"])
            }),
            Self::Aliases => json!({
                "name": text(row, "name"),
                "type": text(row, "type"),
                "enabled": flag(&row["enabled"]),
                "description": text(row, "description")
            }),
            Self::Services => json!({
                "name": text(row, "name"),
                "id": text(row, "id"),
                "description": text(row, "description"),
                "running": flag(&row["running"]),
                "locked": flag(&row["locked"])
            }),
        }
    }
}

fn integer(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

fn flag(value: &Value) -> Option<bool> {
    match integer(value) {
        Some(1) => Some(true),
        Some(0) => Some(false),
        _ => value.as_bool(),
    }
}

fn text(row: &Value, key: &str) -> Option<String> {
    let mut result = field(&row[key])?;
    if result.trim().is_empty() {
        return None;
    }
    // Make truncated rule targets visibly incomplete.
    if row[key].as_str().is_some_and(|s| s.len() > result.len()) {
        result.push('…');
    }
    Some(result)
}

fn address(row: &Value, primary: &str, family: &str) -> Option<String> {
    text(row, primary).or_else(|| text(&row[family][0], "ipaddr"))
}

fn target(row: &Value, key: &str, inverted: &str) -> Option<String> {
    let value = text(row, key)?;
    Some(if flag(&row[inverted]) == Some(true) {
        format!("! {value}")
    } else {
        value
    })
}

fn expiry(row: &Value) -> Option<String> {
    if flag(&row["permanent"]) == Some(true) {
        Some("Permanent".into())
    } else if flag(&row["expired"]) == Some(true) {
        Some("Expired".into())
    } else {
        // FreeBSD arp reports remaining seconds. OPNsense uses -1 when unavailable.
        integer(&row["expires"]).map(|seconds| format!("{seconds} s"))
    }
}

pub(super) async fn list(
    _: RequireAuth,
    Extension(service): Shared,
    Path(name): Path<String>,
) -> Result<impl IntoResponse, Error> {
    let view = match name.as_str() {
        "interfaces" => View::Interfaces,
        "clients" => View::Clients,
        "rules" => View::Rules,
        "aliases" => View::Aliases,
        "services" => View::Services,
        _ => return Err((StatusCode::NOT_FOUND, "Unknown OPNsense view.")),
    };
    let api = service.required().await?;
    let payload = api.request(view.endpoint(), false).await?;
    let rows = payload["rows"].as_array().ok_or(INVALID)?;
    let total = integer(&payload["total"])
        .unwrap_or_default()
        .max(rows.len() as u64);
    let mut items = Vec::with_capacity(rows.len().min(ROW_LIMIT));
    for row in rows.iter().take(ROW_LIMIT) {
        if !row.is_object() {
            return Err(INVALID);
        }
        items.push(view.project(row));
    }
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(Listing {
            total,
            truncated: total > items.len() as u64,
            items,
            at: runtime::now(),
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_views_preserve_unknowns_and_inversions() {
        let rule = View::Rules.project(&json!({
            "interface":"WAN","interfacenot":"1",
            "source_net":"lan","source_not":1, "destination_net":"any","destination_not":0,
            "enabled":"0", "log":"unknown"
        }));
        assert_eq!(rule["interface"], "! WAN");
        assert_eq!(rule["source"], "! lan");
        assert_eq!(rule["destination"], "any");
        assert_eq!(rule["enabled"], false);
        assert!(rule["log"].is_null());
        let nic = View::Interfaces.project(&json!({"ipv4":[{"ipaddr":"192.0.2.1/24"}]}));
        assert_eq!(nic["ipv4"], "192.0.2.1/24");
        assert!(nic["rx"].is_null());
        assert_eq!(expiry(&json!({"expires":-1})), None);
        assert_eq!(
            expiry(&json!({"permanent":true})).as_deref(),
            Some("Permanent")
        );
        assert_eq!(expiry(&json!({"expired":true})).as_deref(), Some("Expired"));
    }
}

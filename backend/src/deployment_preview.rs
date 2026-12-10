use crate::{AppState, RequireAuth, ansible::AnsibleDeployParams};
use axum::{Json, extract::State, http::StatusCode};
use serde_json::{Value, json};
use std::sync::Arc;
pub async fn infrastructure(s: &AppState, p: &AnsibleDeployParams) -> Result<(), String> {
    let node = p.node.as_deref().unwrap_or(&s.default_node);
    let nodes = s.proxmox.get_nodes().await?;
    if !nodes["data"]
        .as_array()
        .is_some_and(|a| a.iter().any(|n| n["node"] == node))
    {
        return Err("Selected node is unavailable".into());
    }
    s.proxmox
        .validate_storage(node, &p.storage_pool, "rootdir")
        .await?;
    if p.ostemplate.is_none() {
        s.proxmox
            .validate_storage(node, &p.template_storage, "vztmpl")
            .await?;
    }
    for m in &p.mountpoints {
        if let Some(pool) = &m.storage {
            s.proxmox.validate_storage(node, pool, "rootdir").await?;
        }
    }
    if !s
        .proxmox
        .get_network_bridges(node)
        .await?
        .contains(&p.net_bridge)
    {
        return Err("Selected network bridge is unavailable on this node".into());
    }
    Ok(())
}

pub async fn ingress(s: &AppState, p: &AnsibleDeployParams) -> Result<(), String> {
    if p.expose_secureweb {
        let domain = p
            .secureweb_domain
            .as_deref()
            .ok_or("Missing ingress domain")?;
        s.secureweb.check_new_domain(domain).await?;
    }
    Ok(())
}

async fn preview(s: &AppState, mut p: AnsibleDeployParams) -> Result<Value, String> {
    crate::ansible::validate_deploy_params(&p)?;
    if let Some(reference) = &p.recipe {
        let recipe = crate::recipes::resolve(s, &reference.id, reference.version).await?;
        for key in &recipe.required_env {
            if !p.env_vars.contains_key(key) {
                return Err(format!("Recipe requires environment variable {key}"));
            }
        }
    }
    p.node = Some(p.node.clone().unwrap_or_else(|| s.default_node.clone()));
    ingress(s, &p).await?;
    infrastructure(s, &p).await?;
    let db = s.db.as_ref().ok_or("Metadata unavailable")?;
    if p.vmid != 0 {
        let resources = s.proxmox.get_cluster_resources().await?;
        if resources["data"]
            .as_array()
            .is_some_and(|a| a.iter().any(|r| r["vmid"].as_u64() == Some(p.vmid as u64)))
        {
            return Err("VMID is already allocated".into());
        }
        for w in db.list_records("workload").await? {
            if w["active"]["vmid"].as_u64() == Some(p.vmid as u64)
                || w["id"].as_str() == Some(p.vmid.to_string().as_str())
                || w["previous"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|r| r["vmid"].as_u64() == Some(p.vmid as u64)))
            {
                return Err("VMID is reserved by a workload or retained revision".into());
            }
        }
    }
    let image = if p.ostemplate.is_none() {
        crate::oci::OciExtractor::new()?
            .inspect_image(&p.image)
            .await?
    } else {
        json!({"template":p.ostemplate})
    };
    let mut warnings = Vec::<String>::new();
    if p.health.port.or(p.app_port).is_none() {
        warnings.push(
            "No application readiness check is configured; success will confirm guest boot only."
                .into(),
        );
    }
    if p.mountpoints.is_empty() {
        warnings.push("No persistent application volume is configured. Root filesystem data does not transfer to a replacement.".into());
    }
    let attachment = if let Some(id) = &p.database_id {
        crate::databases::application_uri(s, id).await?;
        let app = db
            .get_record("app_database", id)
            .await?
            .ok_or("Unknown application database")?;
        let instance = db
            .get_record(
                "database",
                app["instance_id"]
                    .as_str()
                    .ok_or("Invalid database attachment")?,
            )
            .await?
            .ok_or("Unknown database instance")?;
        if p.ip_address == "dhcp" {
            warnings.push(
                "DHCP address is unknown; confirm its network is allowed by the database.".into(),
            );
        } else {
            let ip = p
                .ip_address
                .split('/')
                .next()
                .unwrap_or("")
                .parse::<std::net::Ipv4Addr>()
                .map_err(|_| "Invalid application address")?;
            if !instance["allowed_cidrs"].as_array().is_some_and(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .any(|cidr| contains(cidr, ip))
            }) {
                return Err(
                    "The application address is outside the database's allowed networks".into(),
                );
            }
        }
        json!({"name":app["name"],"allowed_networks":instance["allowed_cidrs"]})
    } else {
        Value::Null
    };
    let keys: Vec<_> = p.env_vars.keys().collect();
    Ok(
        json!({"checked_at":crate::runtime::now(),"node":p.node,"image":image,"storage":p.storage_pool,"template_storage":p.template_storage,"network":p.net_bridge,"ip":p.ip_address,"persistent_volumes":p.mountpoints,"environment_keys":keys,"database":attachment,"health":p.health,"warnings":warnings,"checks":["Node available","Storage content types available","Network bridge available","Image metadata compatible"],"expires_in_seconds":300}),
    )
}
fn contains(cidr: &str, ip: std::net::Ipv4Addr) -> bool {
    let Some((network, bits)) = cidr.split_once('/') else {
        return false;
    };
    let (Ok(network), Ok(bits)) = (network.parse::<std::net::Ipv4Addr>(), bits.parse::<u32>())
    else {
        return false;
    };
    if bits > 32 {
        return false;
    }
    let mask = if bits == 0 {
        0
    } else {
        u32::MAX << (32 - bits)
    };
    u32::from(network) & mask == u32::from(ip) & mask
}
pub async fn handler(
    _auth: RequireAuth,
    State(s): State<Arc<AppState>>,
    Json(p): Json<AnsibleDeployParams>,
) -> Result<Json<Value>, (StatusCode, String)> {
    tokio::time::timeout(std::time::Duration::from_secs(60), preview(&s, p))
        .await
        .map_err(|_| {
            (
                StatusCode::GATEWAY_TIMEOUT,
                "Deployment checks timed out; retry the review".into(),
            )
        })?
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}
#[cfg(test)]
mod tests {
    #[test]
    fn network_membership() {
        use super::*;
        assert!(contains("192.168.1.0/24", "192.168.1.42".parse().unwrap()));
        assert!(!contains("192.168.2.0/24", "192.168.1.42".parse().unwrap()));
        assert!(contains("0.0.0.0/0", "192.168.1.42".parse().unwrap()));
        assert!(!contains("192.168.1.0/99", "192.168.1.42".parse().unwrap()));
    }
}

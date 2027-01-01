//! Build the overview and inventory from a single Proxmox cluster snapshot.
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    default_node: String,
    read_only: bool,
    cpu: Option<u64>,
    ram: Option<u64>,
    disk: Option<u64>,
    active_lxcs: usize,
    active_vms: usize,
    nodes: Vec<Resource>,
    guests: Vec<Guest>,
    storage: Vec<Storage>,
}

// Keep PVE units on inventory rows: CPU as a fraction, sizes in bytes, uptime in seconds.
#[derive(Serialize)]
struct Resource {
    node: String,
    status: String,
    uptime: Option<u64>,
    cpu: Option<f64>,
    maxcpu: Option<f64>,
    mem: Option<u64>,
    maxmem: Option<u64>,
    disk: Option<u64>,
    maxdisk: Option<u64>,
}

impl Resource {
    fn from_row(row: &Value, node: &str, status: &str, stale: bool) -> Self {
        Self {
            node: node.to_owned(),
            status: status.to_owned(),
            uptime: if stale { None } else { row["uptime"].as_u64() },
            cpu: if stale { None } else { row["cpu"].as_f64() },
            maxcpu: row["maxcpu"].as_f64(),
            mem: if stale { None } else { row["mem"].as_u64() },
            maxmem: row["maxmem"].as_u64(),
            disk: if stale { None } else { row["disk"].as_u64() },
            maxdisk: row["maxdisk"].as_u64(),
        }
    }
}

#[derive(Serialize)]
struct Guest {
    #[serde(flatten)]
    resource: Resource,
    vmid: u64,
    name: String,
    r#type: String,
    template: bool,
    tags: Option<String>,
    #[serde(rename = "canPower")]
    can_power: bool,
    netin: Option<u64>,
    netout: Option<u64>,
    diskread: Option<u64>,
    diskwrite: Option<u64>,
}

// Storage rows can share an underlying filesystem, so keep them separate.
#[derive(Serialize)]
struct Storage {
    node: String,
    name: String,
    r#type: Option<String>,
    status: String,
    used: Option<u64>,
    total: Option<u64>,
    shared: bool,
}

// Exclude incomplete pairs from both totals. A missing sample isn't zero utilization.
fn percent(samples: impl Iterator<Item = (f64, f64)>) -> Option<u64> {
    let (used, total) = samples
        .filter(|&(used, total)| used >= 0. && total > 0.)
        .fold((0., 0.), |(a, b), (x, y)| (a + x, b + y));
    (total > 0.).then(|| (100. * used / total).round() as u64)
}

pub fn overview(
    resources: &Value,
    default_node: &str,
    read_only: bool,
) -> Result<Overview, &'static str> {
    let rows = resources["data"]
        .as_array()
        .ok_or("Invalid Proxmox cluster response")?;
    let mut nodes = Vec::new();
    let mut offline = HashSet::new();
    for row in rows.iter().filter(|row| row["type"] == "node") {
        let Some(node) = row["node"].as_str() else {
            continue;
        };
        let status = row["status"].as_str();
        let stale = status.is_some_and(|s| s != "online");
        if stale {
            offline.insert(node);
        }
        nodes.push(Resource::from_row(
            row,
            node,
            status.unwrap_or("unknown"),
            stale,
        ));
    }
    if nodes.is_empty() {
        return Err("No nodes found in cluster");
    }

    let mut guests = Vec::new();
    let mut storage = Vec::new();
    let (mut active_lxcs, mut active_vms) = (0, 0);
    for row in rows {
        if row["type"] == "storage" {
            let (Some(node), Some(name)) = (row["node"].as_str(), row["storage"].as_str()) else {
                continue;
            };
            let status = if offline.contains(node) {
                "unknown"
            } else {
                row["status"].as_str().unwrap_or("unknown")
            };
            let usable = matches!(status, "available" | "active");
            storage.push(Storage {
                node: node.to_owned(),
                name: name.to_owned(),
                r#type: row["plugintype"].as_str().map(str::to_owned),
                status: status.to_owned(),
                used: row["disk"].as_u64().filter(|_| usable),
                total: row["maxdisk"].as_u64().filter(|v| usable && *v > 0),
                shared: row["shared"] == 1 || row["shared"] == true,
            });
            continue;
        }
        let Some(kind @ ("lxc" | "qemu")) = row["type"].as_str() else {
            continue;
        };
        let Some(vmid) = row["vmid"]
            .as_u64()
            .or_else(|| row["vmid"].as_str()?.parse().ok())
        else {
            continue;
        };
        let node = row["node"].as_str().unwrap_or("unknown");
        let stale = offline.contains(node);
        let status = if stale {
            "unknown"
        } else {
            row["status"].as_str().unwrap_or("unknown")
        };
        let template = row["template"] == 1 || row["template"] == true;
        if status == "running" && !template {
            if kind == "lxc" {
                active_lxcs += 1;
            } else {
                active_vms += 1;
            }
        }
        guests.push(Guest {
            resource: Resource::from_row(row, node, status, stale),
            vmid,
            name: row["name"].as_str().unwrap_or("unnamed").to_owned(),
            r#type: kind.to_owned(),
            template,
            tags: row["tags"].as_str().map(str::to_owned),
            can_power: read_only && !stale && !template && crate::power::allowed(row),
            netin: row["netin"].as_u64().filter(|_| status == "running"),
            netout: row["netout"].as_u64().filter(|_| status == "running"),
            diskread: row["diskread"].as_u64().filter(|_| status == "running"),
            diskwrite: row["diskwrite"].as_u64().filter(|_| status == "running"),
        });
    }

    let cpu = percent(nodes.iter().filter_map(|n| {
        let cores = n.maxcpu.unwrap_or(1.);
        Some((n.cpu? * cores, cores))
    }));
    let ram = percent(
        nodes
            .iter()
            .filter_map(|n| Some((n.mem? as f64, n.maxmem? as f64))),
    );
    let disk = percent(
        nodes
            .iter()
            .filter_map(|n| Some((n.disk? as f64, n.maxdisk? as f64))),
    );
    Ok(Overview {
        default_node: default_node.to_owned(),
        read_only,
        cpu,
        ram,
        disk,
        active_lxcs,
        active_vms,
        nodes,
        guests,
        storage,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn separates_containers_from_vms_and_omits_private_fields() {
        let resources = json!({"data":[
            {"type":"node","node":"a","status":"online","cpu":0.1,"maxcpu":2,"mem":80,"maxmem":100},
            {"type":"node","node":"b","status":"online","cpu":0.5,"maxcpu":6,"mem":20,"maxmem":300},
            {"type":"lxc","node":"a","vmid":"101","name":"web","status":"running","tags":"hostable","description":"private"},
            {"type":"qemu","node":"b","vmid":102,"status":"running"},
            {"type":"lxc","node":"a","vmid":103,"status":"stopped"},
            {"type":"qemu","node":"a","vmid":104,"status":"running","template":1},
            {"type":"storage","node":"a","status":"available","disk":1,"maxdisk":10}
        ]});
        let data = serde_json::to_value(overview(&resources, "a", true).unwrap()).unwrap();
        assert_eq!(data["activeLxcs"], 1);
        assert_eq!(data["activeVms"], 1);
        assert_eq!(data["guests"].as_array().unwrap().len(), 4);
        let guest = &data["guests"][0];
        assert_eq!(guest["type"], "lxc");
        assert_eq!(guest["vmid"], 101);
        assert_eq!(guest["tags"], "hostable");
        assert_eq!(guest["node"], "a");
        assert!(guest.get("description").is_none());
        assert_eq!(data["readOnly"], true);
        assert_eq!(data["defaultNode"], "a");
        assert_eq!(data["cpu"], 40);
        assert_eq!(data["ram"], 25);
        assert!(data["disk"].is_null());
    }

    #[test]
    fn keeps_storage_scoped_and_displays_only_live_counters() {
        let resources = json!({"data":[
            {"type":"storage","node":"a","storage":"data","plugintype":"lvmthin","shared":1,"status":"available","disk":7,"maxdisk":10,"path":"private"},
            {"type":"storage","node":"b","storage":"data","status":"available","disk":4,"maxdisk":10},
            {"type":"storage","node":"a","storage":"cold","status":"unavailable","disk":0,"maxdisk":0},
            {"type":"node","node":"a","status":"online"},
            {"type":"node","node":"b","status":"offline"},
            {"type":"lxc","node":"a","vmid":101,"status":"running","netin":0,"diskwrite":4294967296u64},
            {"type":"qemu","node":"a","vmid":102,"status":"stopped","netin":5000}
        ]});
        let data = serde_json::to_value(overview(&resources, "a", true).unwrap()).unwrap();
        let pools = &data["storage"];
        assert_eq!(
            pools[0],
            json!({"node":"a","name":"data","type":"lvmthin","shared":true,"status":"available","used":7,"total":10})
        );
        assert_eq!(pools[1]["status"], "unknown");
        assert!(pools[1]["used"].is_null());
        assert_eq!(pools[2]["status"], "unavailable");
        assert!(pools[2]["total"].is_null());
        assert_eq!(data["guests"][0]["netin"], 0);
        assert_eq!(data["guests"][0]["diskwrite"], 4294967296u64);
        assert!(data["guests"][1]["netin"].is_null());
    }

    #[test]
    fn ignores_stale_and_incomplete_metrics_but_keeps_offline_inventory() {
        let resources = json!({"data":[
            {"type":"lxc","node":"a","vmid":101,"status":"running","cpu":0.8},
            {"type":"node","node":"a","status":"offline","cpu":0.9,"mem":100,"maxmem":110},
            {"type":"node","node":"b","status":"online","maxmem":200,"disk":1,"maxdisk":0},
            {"type":"node","node":"c","status":"online","mem":30,"maxmem":100}
        ]});
        let stats = overview(&resources, "b", false).unwrap();
        assert_eq!(stats.nodes.len(), 3);
        assert_eq!(stats.active_lxcs, 0);
        assert_eq!(stats.guests[0].resource.status, "unknown");
        assert_eq!(stats.guests[0].resource.cpu, None);
        assert_eq!(stats.cpu, None);
        assert_eq!(stats.ram, Some(30));
        assert_eq!(stats.disk, None);
        assert!(overview(&json!({"data":[]}), "b", false).is_err());
    }
}

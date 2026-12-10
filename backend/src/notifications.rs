//! Persistent webhook delivery with retry, episode IDs and recovery transitions.
use crate::{AppState, runtime};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Digest;
use std::{collections::BTreeMap, sync::Arc};
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Alert {
    key: String,
    resource_id: String,
    resource_name: String,
    message: String,
    first_seen: u64,
}
#[derive(Default, Serialize, Deserialize)]
struct Delivery {
    observed: BTreeMap<String, Alert>,
    delivered: BTreeMap<String, Alert>,
    #[serde(default)]
    attempts: u32,
    #[serde(default)]
    next_attempt_at: u64,
    last_attempt_at: Option<u64>,
    last_success_at: Option<u64>,
    error: Option<String>,
}
fn digest(value: &str) -> String {
    hex::encode(sha2::Sha256::digest(value.as_bytes()))
}
fn alert_key(resource: &str, message: &str) -> String {
    // Alert identity must not include volatile payloads: an error whose text
    // changes every cycle would otherwise become a new alert that never resolves.
    let class = message
        .split([':', ';'])
        .next()
        .unwrap_or(message)
        .split_whitespace()
        .map(|word| {
            if word.chars().any(|c| c.is_ascii_digit()) {
                "<n>"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    digest(&format!("{resource}:{class}"))
}
fn clean(message: &str, secrets: &[String]) -> String {
    let mut text = message.to_string();
    for secret in secrets {
        if secret.len() >= 4 {
            text = text.replace(secret, "[redacted]");
        }
    }
    text.split_whitespace()
        .map(|word| {
            if word.contains("://") {
                "[connection redacted]"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(1000)
        .collect()
}
fn observed(
    reports: &[Value],
    old: &BTreeMap<String, Alert>,
    secrets: &[String],
    now: u64,
) -> BTreeMap<String, Alert> {
    let mut active = BTreeMap::new();
    for report in reports {
        let id = report["id"].as_str().unwrap_or("manager");
        if let Some(messages) = report["alerts"].as_array() {
            for value in messages.iter().filter_map(Value::as_str) {
                let message = clean(value, secrets);
                let key = alert_key(id, &message);
                let first_seen = old.get(&key).map(|a| a.first_seen).unwrap_or(now);
                active.insert(
                    key.clone(),
                    Alert {
                        key,
                        resource_id: id.into(),
                        resource_name: report["name"].as_str().unwrap_or(id).into(),
                        message,
                        first_seen,
                    },
                );
            }
        }
    }
    active
}
fn transitions(state: &Delivery) -> Vec<Value> {
    let mut changes = Vec::new();
    for (key, a) in &state.observed {
        if state
            .delivered
            .get(key)
            .is_none_or(|old| old.first_seen != a.first_seen)
        {
            changes.push(json!({"event_id":digest(&format!("{key}:{}:active",a.first_seen)),"state":"active","alert":a}));
        }
    }
    for (key, a) in &state.delivered {
        if !state.observed.contains_key(key) {
            changes.push(json!({"event_id":digest(&format!("{key}:{}:resolved",a.first_seen)),"state":"resolved","alert":a}));
        }
    }
    changes
}
async fn load(s: &AppState) -> Result<Delivery, String> {
    s.db.as_ref()
        .ok_or("Metadata unavailable")?
        .get_record("alert_delivery", "default")
        .await?
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())
        .map(|v| v.unwrap_or_default())
}
pub async fn view(s: &AppState) -> Result<Value, String> {
    let state = load(s).await?;
    Ok(
        json!({"configured":std::env::var("HOSTABLE_ALERT_WEBHOOK_URL").is_ok_and(|v|!v.is_empty()),"active_alerts":state.observed.len(),"pending_transitions":transitions(&state).len(),"last_attempt_at":state.last_attempt_at,"last_success_at":state.last_success_at,"next_attempt_at":state.next_attempt_at,"error":state.error}),
    )
}
async fn send(url: &str, changes: &[Value]) -> Result<(), String> {
    let url = reqwest::Url::parse(url).map_err(|_| "Invalid alert webhook URL")?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err("Alert webhook must be HTTPS without URL credentials or fragments".into());
    }
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(10));
    if let Some(path) = std::env::var_os("HOSTABLE_ALERT_WEBHOOK_CA_CERT") {
        let pem = std::fs::read(path).map_err(|_| "Cannot read alert webhook CA certificate")?;
        builder = builder.add_root_certificate(
            reqwest::Certificate::from_pem(&pem)
                .map_err(|_| "Invalid alert webhook CA certificate")?,
        );
    }
    let client = builder
        .build()
        .map_err(|_| "Cannot initialize alert delivery")?;
    let mut request = client
        .post(url)
        .json(&json!({"source":"hostable","events":changes}));
    if let Ok(token) = std::env::var("HOSTABLE_ALERT_WEBHOOK_TOKEN") {
        request = request.bearer_auth(token);
    }
    let response = request
        .send()
        .await
        .map_err(|_| "Webhook delivery failed; automatic retry is pending")?;
    if !response.status().is_success() {
        return Err("Webhook rejected delivery; automatic retry is pending".into());
    }
    Ok(())
}
pub async fn process(s: &Arc<AppState>, reports: &[Value]) -> Result<(), String> {
    let _guard = SERIAL.lock().await;
    let db = s.db.as_ref().ok_or("Metadata unavailable")?;
    let mut state = load(s).await?;
    let mut secrets = Vec::new();
    for w in db.list_records("workload").await? {
        if let Some(spec) = w["active"]["spec"].as_str() {
            if let Ok(p) = crate::workloads::request(spec) {
                secrets.extend(p.env_vars.into_values());
            }
        }
    }
    let now = runtime::now();
    state.observed = observed(reports, &state.observed, &secrets, now);
    db.put_record("alert_delivery", "default", &json!(state))
        .await?;
    let changes = transitions(&state);
    let url = std::env::var("HOSTABLE_ALERT_WEBHOOK_URL").unwrap_or_default();
    if url.is_empty() || changes.is_empty() || now < state.next_attempt_at {
        return Ok(());
    }
    // One bounded batch per collection cycle. A crash after delivery can repeat an event;
    // stable event IDs allow receivers to deduplicate that acknowledgement window.
    let changes = changes.into_iter().take(100).collect::<Vec<_>>();
    state.last_attempt_at = Some(now);
    match send(&url, &changes).await {
        Ok(()) => {
            for change in &changes {
                let key = change["alert"]["key"]
                    .as_str()
                    .ok_or("Invalid alert transition")?;
                if change["state"] == "resolved" {
                    state.delivered.remove(key);
                } else {
                    state.delivered.insert(
                        key.into(),
                        serde_json::from_value(change["alert"].clone())
                            .map_err(|e| e.to_string())?,
                    );
                }
            }
            state.last_success_at = Some(now);
            state.next_attempt_at = 0;
            state.attempts = 0;
            state.error = None;
        }
        Err(e) => {
            state.attempts = state.attempts.saturating_add(1);
            state.next_attempt_at = now + (60u64 << state.attempts.min(6)).min(3600);
            state.error = Some(e);
        }
    }
    db.put_record("alert_delivery", "default", &json!(state))
        .await?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn webhook_rejects_plaintext_and_url_credentials_before_network() {
        assert!(
            send("http://127.0.0.1:1", &[])
                .await
                .unwrap_err()
                .contains("HTTPS")
        );
        assert!(
            send("https://user:password@127.0.0.1:1", &[])
                .await
                .unwrap_err()
                .contains("HTTPS")
        );
    }
    #[test]
    fn transitions_deduplicate_recover_and_redact() {
        let report = json!({"id":"app","name":"Web","alerts":["Backup overdue","Connection https://user:password@host failed: secret-value"]});
        let mut state = Delivery::default();
        state.observed = observed(
            &[report.clone()],
            &state.observed,
            &["secret-value".into()],
            10,
        );
        let events = transitions(&state);
        assert_eq!(events.len(), 2);
        assert!(!serde_json::to_string(&events).unwrap().contains("password"));
        assert!(
            !serde_json::to_string(&events)
                .unwrap()
                .contains("secret-value")
        );
        state.delivered = state.observed.clone();
        assert!(transitions(&state).is_empty());
        state.observed = observed(
            &[report.clone()],
            &state.observed,
            &["secret-value".into()],
            20,
        );
        assert!(transitions(&state).is_empty());
        state.observed.clear();
        assert!(transitions(&state).iter().all(|e| e["state"] == "resolved"));
        state.delivered.clear();
        state.observed = observed(&[report], &state.observed, &["secret-value".into()], 30);
        assert_ne!(events[0]["event_id"], transitions(&state)[0]["event_id"]);
    }

    #[test]
    fn alert_identity_survives_variable_error_text() {
        let first = json!({"id":"app","name":"Web","alerts":["Last update: error 101"]});
        let second = json!({"id":"app","name":"Web","alerts":["Last update: error 202"]});
        let mut state = Delivery::default();
        state.observed = observed(&[first], &state.observed, &[], 10);
        let keys: Vec<_> = state.observed.keys().cloned().collect();
        state.delivered = state.observed.clone();
        state.observed = observed(&[second], &state.observed, &[], 20);
        assert_eq!(
            state.observed.keys().cloned().collect::<Vec<_>>(),
            keys,
            "variable error payloads must not create a new alert identity"
        );
        assert!(transitions(&state).is_empty());
    }
}

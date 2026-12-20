// SPDX-License-Identifier: Apache-2.0
//! Poll enabled services for readiness (dashboard + HelixTest pre-flight).

use std::collections::HashSet;

use serde::Serialize;

use crate::error::CoreError;
use crate::registry::{ServiceId, ServiceRegistry};

#[derive(Debug, Clone, Serialize)]
pub struct ServiceHealth {
    pub service: String,
    pub url: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_code: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub struct HealthAggregator;

impl HealthAggregator {
    /// HTTP GET per unique health URL; treats 2xx as healthy.
    pub async fn poll(registry: &ServiceRegistry) -> Result<Vec<ServiceHealth>, CoreError> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .map_err(|e| CoreError::Health(e.to_string()))?;

        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for e in &registry.entries {
            let Some(url) = &e.health_url else {
                continue;
            };
            let url_s = url.to_string();
            if !seen.insert(url_s.clone()) {
                continue;
            }
            match client.get(url.clone()).send().await {
                Ok(resp) => {
                    let code = resp.status().as_u16();
                    let ok = resp.status().is_success();
                    out.push(ServiceHealth {
                        service: e.id.to_string(),
                        url: url_s,
                        ok,
                        status_code: Some(code),
                        error: if ok {
                            None
                        } else {
                            Some(format!("HTTP {code}"))
                        },
                    });
                }
                Err(err) => out.push(ServiceHealth {
                    service: e.id.to_string(),
                    url: url_s,
                    ok: false,
                    status_code: None,
                    error: Some(err.to_string()),
                }),
            }
        }
        // `/health` is the gateway's; it stays 200 when one API inside cannot work (WES,
        // TES or TRS on SQLite answer 503). Ask each deployed API for its service-info.
        for e in registry.entries.iter().filter(|e| e.deploy) {
            let (Some(health), Some(path)) = (&e.health_url, service_info_path(e.id)) else {
                continue;
            };
            let mut url = health.clone();
            url.set_path(path);
            let url_s = url.to_string();
            let (ok, status_code, error) = match client.get(url).send().await {
                Ok(resp) => {
                    let code = resp.status().as_u16();
                    let ok = resp.status().is_success();
                    (ok, Some(code), (!ok).then(|| format!("HTTP {code}")))
                }
                Err(err) => (false, None, Some(err.to_string())),
            };
            out.push(ServiceHealth {
                service: format!("{} api", e.id),
                url: url_s,
                ok,
                status_code,
                error,
            });
        }
        Ok(out)
    }
}

/// The GA4GH info endpoint of an API served by the Ferrum gateway.
pub fn service_info_path(id: ServiceId) -> Option<&'static str> {
    Some(match id {
        ServiceId::Drs => "/ga4gh/drs/v1/service-info",
        ServiceId::Htsget => "/ga4gh/htsget/v1/reads/service-info",
        ServiceId::Wes => "/ga4gh/wes/v1/service-info",
        ServiceId::Tes => "/ga4gh/tes/v1/service-info",
        ServiceId::Beacon => "/ga4gh/beacon/v2/info",
        ServiceId::Trs => "/ga4gh/trs/v2/service-info",
        ServiceId::Auth => return None,
    })
}

// SPDX-License-Identifier: Apache-2.0
use std::fs;
use std::path::{Path, PathBuf};

use lab_kit_core::{
    is_bra_enabled, is_co_deploy, is_federated_node, is_solum_enabled, is_tls_enabled,
    tes_slurm_config, Ga4ghInfraMode, LabKitConfig, ServiceId, ServiceRegistry,
};
use serde_yaml::{Mapping, Value};

use crate::routing::{
    write_external_upstreams_next_to_compose, write_traefik_dynamic_proxy_next_to_compose,
};
use crate::DeployError;

/// Options for [`generate_compose_file`].
#[derive(Debug, Clone, Default)]
pub struct ComposeOptions {
    /// Merge ga4gh-infra even when `[ga4gh_infra]` is unset.
    pub with_ga4gh_infra: bool,
    /// Merge Solum sidecar even when `[solum]` is unset.
    pub with_solum: bool,
    /// Merge BRA workbench even when `[bra]` is unset.
    pub with_bra: bool,
    /// Use unpublished per-service image fragments instead of the monolith gateway.
    pub legacy_per_service: bool,
}

fn fragment_path(fragments_dir: &Path, name: &str) -> PathBuf {
    fragments_dir.join(name)
}

fn merge_fragment(merged: &mut Value, fragments_dir: &Path, file: &str) -> Result<(), DeployError> {
    let p = fragment_path(fragments_dir, file);
    if !p.exists() {
        return Ok(());
    }
    let raw = fs::read_to_string(&p)?;
    let patch: Value = serde_yaml::from_str(&raw)?;
    merge_yaml(merged, patch);
    Ok(())
}

/// Merge `docker-compose.base.yml` with gateway (or legacy fragments) and return YAML.
pub fn render_compose_yaml(
    cfg: &LabKitConfig,
    fragments_dir: &Path,
    options: &ComposeOptions,
) -> Result<String, DeployError> {
    let registry = ServiceRegistry::from_config(cfg);
    let base_raw = fs::read_to_string(fragment_path(fragments_dir, "docker-compose.base.yml"))?;
    let mut merged: Value = serde_yaml::from_str(&base_raw)?;

    let any_ga4gh_deploy = registry.entries.iter().any(|e| {
        e.deploy
            && matches!(
                e.id,
                ServiceId::Drs
                    | ServiceId::Htsget
                    | ServiceId::Wes
                    | ServiceId::Tes
                    | ServiceId::Beacon
                    | ServiceId::Trs
            )
    });

    if options.legacy_per_service {
        for e in &registry.entries {
            if !e.deploy {
                continue;
            }
            match e.id {
                ServiceId::Drs => {
                    merge_fragment(&mut merged, fragments_dir, "docker-compose.drs.yml")?
                }
                ServiceId::Htsget => {
                    merge_fragment(&mut merged, fragments_dir, "docker-compose.htsget.yml")?
                }
                ServiceId::Wes => {
                    merge_fragment(&mut merged, fragments_dir, "docker-compose.wes.yml")?
                }
                ServiceId::Tes => {
                    merge_fragment(&mut merged, fragments_dir, "docker-compose.tes.yml")?
                }
                ServiceId::Beacon => {
                    merge_fragment(&mut merged, fragments_dir, "docker-compose.beacon.yml")?
                }
                ServiceId::Trs => {
                    merge_fragment(&mut merged, fragments_dir, "docker-compose.trs.yml")?
                }
                ServiceId::Auth => {
                    merge_fragment(&mut merged, fragments_dir, "docker-compose.auth.yml")?
                }
            }
        }
    } else if any_ga4gh_deploy {
        merge_fragment(&mut merged, fragments_dir, "docker-compose.gateway.yml")?;
        apply_enable_flags(&mut merged, &registry)?;
        apply_gateway_image(&mut merged, cfg, options.with_ga4gh_infra)?;
    }

    if lab_kit_core::is_field_edge(cfg) {
        merge_fragment(&mut merged, fragments_dir, "edge.yml")?;
    }

    apply_lab_kit_runtime_env(&mut merged, cfg, &registry)?;

    let ga4gh = cfg.ga4gh_infra.as_ref();
    let force_infra = options.with_ga4gh_infra;
    let co_deploy = force_infra || is_co_deploy(cfg);
    let external_infra = ga4gh.is_some_and(|g| g.enabled && g.mode == Ga4ghInfraMode::External);

    if co_deploy {
        merge_fragment(&mut merged, fragments_dir, "infra.yml")?;
        merge_fragment(&mut merged, fragments_dir, "co-deploy.yml")?;
        if let Some(g) = ga4gh {
            apply_broker_port(&mut merged, g.broker_port)?;
        }
    } else if external_infra {
        merge_fragment(&mut merged, fragments_dir, "co-deploy-external.yml")?;
        if let Some(g) = ga4gh {
            apply_external_infra_urls(&mut merged, g)?;
        }
    }

    let solum = options.with_solum || is_solum_enabled(cfg);
    if solum {
        merge_fragment(&mut merged, fragments_dir, "solum.yml")?;
        apply_solum_defaults(&mut merged, cfg)?;
    }

    let bra = options.with_bra || is_bra_enabled(cfg);
    if bra {
        merge_fragment(&mut merged, fragments_dir, "bra.yml")?;
    }

    if is_tls_enabled(cfg) {
        merge_fragment(&mut merged, fragments_dir, "tls.yml")?;
    }

    Ok(serde_yaml::to_string(&merged)?)
}

pub fn write_compose_sidecars(
    cfg: &LabKitConfig,
    compose_output: &Path,
) -> Result<(), DeployError> {
    write_external_upstreams_next_to_compose(cfg, compose_output)?;
    write_traefik_dynamic_proxy_next_to_compose(cfg, compose_output)?;
    if is_tls_enabled(cfg) {
        write_tls_dynamic_next_to_compose(compose_output)?;
    }
    Ok(())
}

const TLS_TRAEFIK_DYNAMIC: &str = r#"http:
  routers:
    ferrum:
      rule: PathPrefix(`/`)
      service: ferrum
      entryPoints:
        - websecure
      tls: {}
  services:
    ferrum:
      loadBalancer:
        servers:
          - url: http://ferrum-gateway:8080
"#;

fn write_tls_dynamic_next_to_compose(compose_output: &Path) -> Result<(), DeployError> {
    let out_path: PathBuf = compose_output
        .parent()
        .unwrap_or(Path::new("."))
        .join("tls-traefik-dynamic.yaml");
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&out_path, TLS_TRAEFIK_DYNAMIC)?;
    Ok(())
}

/// Merge `docker-compose.base.yml` with gateway (or legacy fragments) into `output_path`.
pub fn generate_compose_file(
    cfg: &LabKitConfig,
    fragments_dir: &Path,
    output_path: &Path,
    options: &ComposeOptions,
) -> Result<(), DeployError> {
    let out = render_compose_yaml(cfg, fragments_dir, options)?;
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(output_path, out)?;
    write_compose_sidecars(cfg, output_path)?;
    Ok(())
}

fn gateway_env_map(merged: &mut Value) -> Result<&mut Mapping, DeployError> {
    let services = merged
        .as_mapping_mut()
        .ok_or_else(|| DeployError::Msg("compose root must be a mapping".into()))?
        .entry(Value::String("services".into()))
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    let services_map = services
        .as_mapping_mut()
        .ok_or_else(|| DeployError::Msg("services must be a mapping".into()))?;
    let gateway = services_map
        .entry(Value::String("ferrum-gateway".into()))
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    let gateway_map = gateway
        .as_mapping_mut()
        .ok_or_else(|| DeployError::Msg("ferrum-gateway must be a mapping".into()))?;
    let env = gateway_map
        .entry(Value::String("environment".into()))
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    env.as_mapping_mut()
        .ok_or_else(|| DeployError::Msg("ferrum-gateway.environment must be a mapping".into()))
}

fn insert_env(env: &mut Mapping, key: &str, value: impl Into<String>) {
    env.insert(Value::String(key.into()), Value::String(value.into()));
}

fn apply_gateway_image(
    merged: &mut Value,
    cfg: &LabKitConfig,
    with_ga4gh_infra: bool,
) -> Result<(), DeployError> {
    let apis = crate::deployed_standards(cfg);
    let variant = crate::FerrumImageVariant::select(
        &apis,
        with_ga4gh_infra || is_co_deploy(cfg),
        crate::standard_images_published(),
    );
    let pin = crate::default_ferrum_image_for(variant);
    let services = merged
        .as_mapping_mut()
        .ok_or_else(|| DeployError::Msg("compose root must be a mapping".into()))?
        .get_mut(Value::String("services".into()))
        .and_then(|s| s.as_mapping_mut())
        .ok_or_else(|| DeployError::Msg("services must be a mapping".into()))?;
    let gateway = services
        .get_mut(Value::String("ferrum-gateway".into()))
        .and_then(|g| g.as_mapping_mut())
        .ok_or_else(|| DeployError::Msg("ferrum-gateway must be a mapping".into()))?;
    gateway.insert(
        Value::String("image".into()),
        Value::String(format!("${{FERRUM_IMAGE:-{pin}}}")),
    );
    if variant.serves_postgres_only_apis(&apis) {
        add_postgres(merged)?;
    }
    Ok(())
}

/// Postgres for WES, TES and TRS, which keep their state there only (on SQLite they
/// answer 503). Named volume `ferrum-db`; the password comes from `.env`.
fn add_postgres(merged: &mut Value) -> Result<(), DeployError> {
    let db: Value = serde_yaml::from_str(
        r#"
services:
  ferrum-db:
    image: ${FERRUM_DB_IMAGE:-docker.io/library/postgres:16.10-alpine}
    networks: [lab]
    environment:
      POSTGRES_USER: ferrum
      POSTGRES_DB: ferrum
      POSTGRES_PASSWORD: ${FERRUM_DB_PASSWORD:?set FERRUM_DB_PASSWORD in .env (WES, TES and TRS need Postgres)}
    volumes:
      - ferrum-db:/var/lib/postgresql/data
    restart: unless-stopped
    healthcheck:
      test: ["CMD-SHELL", "pg_isready -U ferrum -d ferrum"]
      interval: 5s
      timeout: 5s
      retries: 20
  ferrum-gateway:
    depends_on:
      ferrum-db:
        condition: service_healthy
volumes:
  ferrum-db: {}
"#,
    )?;
    merge_yaml(merged, db);
    let env = gateway_env_map(merged)?;
    insert_env(
        env,
        "FERRUM_DATABASE__URL",
        "postgres://ferrum:${FERRUM_DB_PASSWORD}@ferrum-db:5432/ferrum",
    );
    Ok(())
}

fn apply_enable_flags(merged: &mut Value, registry: &ServiceRegistry) -> Result<(), DeployError> {
    let env = gateway_env_map(merged)?;
    for id in [
        ServiceId::Drs,
        ServiceId::Htsget,
        ServiceId::Wes,
        ServiceId::Tes,
        ServiceId::Beacon,
        ServiceId::Trs,
    ] {
        if let Some(flag) = id.enable_env() {
            let val = if registry.is_deployed(id) {
                "true"
            } else {
                "false"
            };
            insert_env(env, flag, val);
        }
    }
    Ok(())
}

fn apply_lab_kit_runtime_env(
    merged: &mut Value,
    cfg: &LabKitConfig,
    _registry: &ServiceRegistry,
) -> Result<(), DeployError> {
    let data = NodeData::from_config(cfg);
    let Ok(env) = gateway_env_map(merged) else {
        return Ok(());
    };

    if let Some(drs) = cfg.services.drs.as_ref() {
        if let Some(s3) = &drs.s3 {
            insert_env(env, "FERRUM_STORAGE__BACKEND", "s3");
            insert_env(env, "FERRUM_STORAGE__S3_ENDPOINT", s3.endpoint.as_str());
            insert_env(env, "FERRUM_STORAGE__S3_BUCKET", &s3.bucket);
            insert_env(
                env,
                "FERRUM_STORAGE__S3_ACCESS_KEY_ID",
                "${FERRUM_S3_ACCESS_KEY_ID}",
            );
            insert_env(
                env,
                "FERRUM_STORAGE__S3_SECRET_ACCESS_KEY",
                "${FERRUM_S3_SECRET_ACCESS_KEY}",
            );
            if let Some(region) = &s3.region {
                insert_env(env, "FERRUM_STORAGE__S3_REGION", region);
            }
            // Ferrum v0.5.0 encrypts uploads by default and does not start with S3
            // storage and no key directory (Ferrum ADR-041). The key pair lives in the
            // node's data folder; the gateway creates it on first start. Back it up:
            // the objects in S3 cannot be read without it.
            insert_env(
                env,
                "FERRUM_ENCRYPTION__CRYPT4GH_KEY_DIR",
                CRYPT4GH_KEY_DIR_IN_CONTAINER,
            );
        } else if drs.posix.is_some() {
            insert_env(env, "FERRUM_STORAGE__BACKEND", "local");
            insert_env(env, "FERRUM_STORAGE__BASE_PATH", &data.objects);
            if data.objects_mount.is_some() {
                // Beside a folder of the institute's own there is no room for the key.
                insert_env(
                    env,
                    "FERRUM_ENCRYPTION__CRYPT4GH_KEY_DIR",
                    CRYPT4GH_KEY_DIR_IN_CONTAINER,
                );
            }
        }
    }

    let storage_named = cfg
        .services
        .drs
        .as_ref()
        .is_some_and(|d| d.posix.is_some() || d.s3.is_some());
    if !storage_named {
        insert_env(env, "FERRUM_STORAGE__BACKEND", "local");
        insert_env(env, "FERRUM_STORAGE__BASE_PATH", &data.objects);
    }

    {
        // Not over the Postgres that WES, TES and TRS need (`add_postgres`).
        let has_postgres = env
            .get(Value::String("FERRUM_DATABASE__URL".into()))
            .and_then(Value::as_str)
            .is_some_and(|u| u.starts_with("postgres"));
        let sqlite = cfg.backend.as_ref().is_none_or(|b| b.database == "sqlite");
        if sqlite && !has_postgres {
            insert_env(
                env,
                "FERRUM_DATABASE__URL",
                format!("sqlite:{SQLITE_IN_CONTAINER}"),
            );
        }
    }

    if let Some(africa) = cfg.africa.as_ref() {
        insert_env(
            env,
            "FERRUM_AFRICA__OFFLINE_FIRST",
            africa.offline_first.to_string(),
        );
        insert_env(
            env,
            "FERRUM_AFRICA__MAX_MEMORY_MB",
            africa.max_memory_mb.to_string(),
        );
        insert_env(
            env,
            "FERRUM_AFRICA__POWER_ENABLED",
            africa.power_monitor.to_string(),
        );
        insert_env(
            env,
            "FERRUM_AFRICA__LOW_POWER_THRESHOLD",
            africa.low_power_threshold.to_string(),
        );
        insert_env(
            env,
            "FERRUM_AFRICA__EMERGENCY_THRESHOLD",
            africa.emergency_threshold.to_string(),
        );
        insert_env(env, "FERRUM_AFRICA__SQLITE_PATH", SQLITE_IN_CONTAINER);
        insert_env(env, "FERRUM_AFRICA__OBJECTS_PATH", &data.objects);
    }

    if let Some(res) = cfg.resources.as_ref() {
        insert_env(
            env,
            "FERRUM_MAX_CONCURRENT_REQUESTS",
            res.max_concurrent_requests.to_string(),
        );
        insert_env(
            env,
            "FERRUM_BACKGROUND_INDEXING",
            res.background_indexing.to_string(),
        );
    }

    if let Some(net) = cfg.network.as_ref() {
        insert_env(
            env,
            "FERRUM_BANDWIDTH_ADAPTIVE",
            net.bandwidth_adaptive.to_string(),
        );
    }

    if let Some(wes) = cfg.services.wes.as_ref() {
        if wes
            .compute_backend
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("slurm"))
        {
            insert_env(env, "FERRUM_WES_BACKEND", "slurm");
        }
        if let Some(slurm) = &wes.slurm {
            if let Some(p) = &slurm.partition {
                insert_env(env, "FERRUM_WES_SLURM_PARTITION", p);
            }
        }
    }
    if let Some(tes) = cfg.services.tes.as_ref() {
        if tes
            .compute_backend
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("slurm"))
        {
            insert_env(env, "FERRUM_TES_BACKEND", "slurm");
        }
        if let Some(slurm) = tes_slurm_config(cfg) {
            if let Some(p) = &slurm.partition {
                insert_env(env, "FERRUM_TES_SLURM_PARTITION", p);
            }
        }
    }

    if lab_kit_core::is_archive_submitter(cfg) {
        insert_env(env, "FERRUM_METADATA_STORE__ENABLED", "true");
    }

    if is_federated_node(cfg) {
        insert_env(env, "FERRUM_AUTH__REQUIRE_AUTH", "true");
    }

    mount_node_data(merged, &data)
}

/// Crypt4GH node key directory in the gateway container, where it cannot lie beside the objects.
const CRYPT4GH_KEY_DIR_IN_CONTAINER: &str = "/data/ferrum/keys";
/// The node's data folder in the gateway container.
const DATA_IN_CONTAINER: &str = "/data";
const SQLITE_IN_CONTAINER: &str = "/data/ferrum.db";

/// Where the node keeps its data, on the host and in the container.
///
/// `lab-kit.toml` names folders of the host. The container sees only what is mounted: a host
/// path in its settings is a folder inside the container, and that is gone with the container.
pub(crate) struct NodeData {
    /// Folder on the host for database, key and, mostly, objects.
    host: String,
    /// Object folder as the container sees it.
    pub(crate) objects: String,
    /// Object folder of its own on the host (an existing collection, for example).
    objects_mount: Option<String>,
}

impl NodeData {
    pub(crate) fn from_config(cfg: &LabKitConfig) -> Self {
        let parent = |p: &str| {
            Path::new(p)
                .parent()
                .map(|d| d.to_string_lossy().into_owned())
                .filter(|d| !d.is_empty() && d != "/")
        };
        let host = cfg
            .backend
            .as_ref()
            .and_then(|b| parent(&b.sqlite_path))
            .unwrap_or_else(|| "~/.ferrum".into());
        let drs = cfg.services.drs.as_ref();
        let wanted = drs
            .and_then(|d| d.posix.as_ref())
            .map(|p| p.root.clone())
            .or_else(|| cfg.backend.as_ref().map(|b| b.objects_path.clone()))
            .unwrap_or_else(|| format!("{host}/objects"));
        let inside = Path::new(&wanted)
            .strip_prefix(&host)
            .ok()
            .map(|rest| rest.to_string_lossy().into_owned());
        let (objects, objects_mount) = match inside {
            // Never the folder itself: database and key would lie among the objects.
            Some(rest) if rest.is_empty() => (format!("{DATA_IN_CONTAINER}/objects"), None),
            Some(rest) => (format!("{DATA_IN_CONTAINER}/{rest}"), None),
            None if drs.is_some_and(|d| d.s3.is_some()) => {
                (format!("{DATA_IN_CONTAINER}/objects"), None)
            }
            None => (wanted.clone(), Some(wanted)),
        };
        Self {
            host,
            objects,
            objects_mount,
        }
    }
}

/// Mounts the node's folders into `ferrum-gateway`, which then runs as their owner.
fn mount_node_data(merged: &mut Value, data: &NodeData) -> Result<(), DeployError> {
    let Some(gateway) = merged
        .get_mut("services")
        .and_then(|s| s.get_mut("ferrum-gateway"))
        .and_then(Value::as_mapping_mut)
        .filter(|g| g.contains_key("image"))
    else {
        return Ok(());
    };
    let bind = |source: String, target: &str| -> Value {
        let text = |s: &str| Value::String(s.into());
        let mut mount = Mapping::new();
        mount.insert(text("type"), text("bind"));
        mount.insert(text("source"), Value::String(source));
        mount.insert(text("target"), text(target));
        // Docker would create a missing folder for root, and the gateway could not write there.
        let mut options = Mapping::new();
        options.insert(text("create_host_path"), Value::Bool(false));
        mount.insert(text("bind"), Value::Mapping(options));
        Value::Mapping(mount)
    };
    let home = |p: &str| match p.strip_prefix("~/") {
        Some(rest) => format!("$HOME/{rest}"),
        None => p.to_string(),
    };
    let mounts = gateway
        .entry(Value::String("volumes".into()))
        .or_insert_with(|| Value::Sequence(Vec::new()))
        .as_sequence_mut()
        .ok_or_else(|| DeployError::Msg("ferrum-gateway.volumes must be a list".into()))?;
    mounts.push(bind(
        format!("${{FERRUM_DATA_DIR:-{}}}", home(&data.host)),
        DATA_IN_CONTAINER,
    ));
    if let Some(dir) = &data.objects_mount {
        mounts.push(bind(home(dir), dir));
    }
    gateway.insert(
        Value::String("user".into()),
        Value::String("${FERRUM_UID:-65532}:${FERRUM_GID:-65532}".into()),
    );
    Ok(())
}

fn apply_broker_port(merged: &mut Value, broker_port: u16) -> Result<(), DeployError> {
    if broker_port == 8180 {
        return Ok(());
    }
    let Some(root) = merged.as_mapping_mut() else {
        return Ok(());
    };
    let Some(services) = root
        .get_mut(Value::String("services".into()))
        .and_then(|v| v.as_mapping_mut())
    else {
        return Ok(());
    };
    let Some(broker) = services
        .get_mut(Value::String("aai-broker".into()))
        .and_then(|v| v.as_mapping_mut())
    else {
        return Ok(());
    };
    // Same bind as infra.yml: the mock IdP stack listens on 127.0.0.1 unless
    // GA4GH_INFRA_BIND says otherwise.
    let ports = Value::Sequence(vec![Value::String(format!(
        "${{GA4GH_INFRA_BIND:-127.0.0.1}}:{broker_port}:8080"
    ))]);
    broker.insert(Value::String("ports".into()), ports);
    Ok(())
}

fn apply_external_infra_urls(
    merged: &mut Value,
    ga4gh: &lab_kit_core::Ga4ghInfraSection,
) -> Result<(), DeployError> {
    let env = gateway_env_map(merged)?;
    let broker = ga4gh.broker_port;
    let issuer = format!("http://127.0.0.1:{broker}");
    let jwks = format!("{issuer}/jwks.json");
    let registry_url = ga4gh
        .service_registry_url
        .clone()
        .unwrap_or_else(|| "http://127.0.0.1:8183".into());
    env.insert(
        Value::String("FERRUM_AUTH__JWKS_URL".into()),
        Value::String(jwks),
    );
    env.insert(
        Value::String("FERRUM_AUTH__ISSUER".into()),
        Value::String(issuer),
    );
    env.insert(
        Value::String("FERRUM_DISCOVERY__SERVICE_REGISTRY_URL".into()),
        Value::String(registry_url),
    );
    env.insert(
        Value::String("FERRUM_DISCOVERY__REGISTRATION_API_KEY_ENV".into()),
        Value::String(ga4gh.registration_api_key_env.clone()),
    );
    Ok(())
}

fn apply_solum_defaults(merged: &mut Value, cfg: &LabKitConfig) -> Result<(), DeployError> {
    let env = gateway_env_map(merged)?;
    if let Some(solum) = cfg.solum.as_ref() {
        if let Some(ref subject) = solum.default_subject {
            env.insert(
                Value::String("FERRUM_SOLUM__DEFAULT_SUBJECT".into()),
                Value::String(subject.clone()),
            );
        }
        if let Some(ref purpose) = solum.default_purpose {
            env.insert(
                Value::String("FERRUM_SOLUM__DEFAULT_PURPOSE".into()),
                Value::String(purpose.clone()),
            );
        }
        env.insert(
            Value::String("FERRUM_SOLUM__TIMEOUT_SECS".into()),
            Value::String(solum.timeout_secs.to_string()),
        );
        if let Some(ref token) = solum.sidecar_token {
            if !token.is_empty() {
                insert_env(env, "FERRUM_SOLUM__SIDECAR_TOKEN", "${SOLUM_SIDECAR_TOKEN}");
            }
        }
    }

    // Merge depends_on without clobbering ga4gh-infra broker deps.
    let patch: Value = serde_yaml::from_str(
        r#"
services:
  ferrum-gateway:
    depends_on:
      solum-sidecar:
        condition: service_started
"#,
    )?;
    merge_yaml(merged, patch);
    Ok(())
}

fn merge_yaml(base: &mut Value, patch: Value) {
    match (base, patch) {
        (Value::Mapping(bm), Value::Mapping(pm)) => {
            for (k, v) in pm {
                if let Some(existing) = bm.get_mut(&k) {
                    merge_yaml(existing, v);
                } else {
                    bm.insert(k, v);
                }
            }
        }
        (b, p) => *b = p,
    }
}

#[cfg(test)]
mod tests {
    use lab_kit_core::parse_config;

    use super::*;

    fn fragments() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/docker-compose")
    }

    #[test]
    fn field_edge_compose_includes_gateway_overlay() {
        let raw = include_str!("../../../config/profiles/field-edge.toml");
        let cfg = parse_config(raw).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("docker-compose.yml");
        generate_compose_file(&cfg, &fragments(), &out, &ComposeOptions::default()).unwrap();
        let merged = std::fs::read_to_string(&out).unwrap();
        assert!(merged.contains("ferrum-gateway"));
        assert!(merged.contains("ghcr.io/synapticfour/ferrum"));
        assert!(
            merged.contains("-edge"),
            "field-edge should pin the edge image variant, got compose without -edge"
        );
        assert!(!merged.contains("-edge-infra"));
        assert!(merged.contains("FERRUM_SERVICES__ENABLE_BEACON"));
        assert!(merged.contains("FERRUM_AFRICA__OFFLINE_FIRST"));
        assert!(!merged.contains("synapticfour/ferrum-beacon"));
        serde_yaml::from_str::<serde_yaml::Value>(&merged).expect("valid YAML");
    }

    #[test]
    fn archive_submitter_enables_metadata_store_and_edge_image() {
        let raw = include_str!("../../../config/profiles/archive-submitter.toml");
        let cfg = parse_config(raw).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("docker-compose.yml");
        generate_compose_file(&cfg, &fragments(), &out, &ComposeOptions::default()).unwrap();
        let merged = std::fs::read_to_string(&out).unwrap();
        assert!(
            merged.contains("FERRUM_METADATA_STORE__ENABLED"),
            "archive-submitter must enable Metadata Store"
        );
        assert!(merged.contains("-edge"));
        serde_yaml::from_str::<serde_yaml::Value>(&merged).expect("valid YAML");
    }

    #[test]
    fn federated_node_merges_infra_tls_require_auth_and_edge_infra() {
        let raw = include_str!("../../../config/profiles/federated-node.toml");
        let cfg = parse_config(raw).unwrap();
        assert!(lab_kit_core::is_federated_node(&cfg));
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("docker-compose.yml");
        generate_compose_file(&cfg, &fragments(), &out, &ComposeOptions::default()).unwrap();
        let merged = std::fs::read_to_string(&out).unwrap();
        assert!(merged.contains("aai-broker"));
        assert!(merged.contains("tls-proxy"));
        assert!(merged.contains("FERRUM_TLS_PORT"));
        assert!(merged.contains("FERRUM_AUTH__REQUIRE_AUTH"));
        assert!(merged.contains("FERRUM_DISCOVERY__AUTO_REGISTER"));
        assert!(merged.contains("FERRUM_SERVICES__ENABLE_BEACON"));
        assert!(merged.contains("FERRUM_SERVICES__ENABLE_DRS"));
        assert!(
            merged.contains("-edge-infra"),
            "federated-node should pin edge-infra (Beacon/DRS + ga4gh-infra)"
        );
        assert!(!merged.contains("FERRUM_SERVICES__ENABLE_WES: \"true\""));
        let tls_dyn = dir.path().join("tls-traefik-dynamic.yaml");
        assert!(
            tls_dyn.is_file(),
            "federated-node must write tls-traefik-dynamic.yaml next to compose"
        );
        serde_yaml::from_str::<serde_yaml::Value>(&merged).expect("valid YAML");
    }

    #[test]
    fn field_edge_infra_profile_merges_ga4gh_stack() {
        let raw = include_str!("../../../config/profiles/field-edge+infra.toml");
        let cfg = parse_config(raw).unwrap();
        assert!(lab_kit_core::is_co_deploy(&cfg));
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("docker-compose.yml");
        generate_compose_file(&cfg, &fragments(), &out, &ComposeOptions::default()).unwrap();
        let merged = std::fs::read_to_string(&out).unwrap();
        assert!(merged.contains("aai-broker"));
        assert!(merged.contains("mock-idp"));
        assert!(merged.contains("FERRUM_AUTH__JWKS_URL"));
        assert!(merged.contains("FERRUM_SERVICES__ENABLE_PASSPORTS"));
        assert!(merged.contains("FERRUM_DISCOVERY__ENABLED"));
        assert!(merged.contains("8180:8080"));
        assert!(
            merged.contains("-edge-infra"),
            "field-edge+infra should pin edge-infra"
        );
        serde_yaml::from_str::<serde_yaml::Value>(&merged).expect("valid YAML");
    }

    #[test]
    fn cli_with_ga4gh_infra_flag_merges_infra_without_config() {
        let raw = include_str!("../../../config/profiles/field-edge.toml");
        let cfg = parse_config(raw).unwrap();
        assert!(!lab_kit_core::is_co_deploy(&cfg));
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("docker-compose.yml");
        generate_compose_file(
            &cfg,
            &fragments(),
            &out,
            &ComposeOptions {
                with_ga4gh_infra: true,
                ..Default::default()
            },
        )
        .unwrap();
        let merged = std::fs::read_to_string(&out).unwrap();
        assert!(merged.contains("aai-broker"));
        assert!(merged.contains("FERRUM_AUTH__JWKS_URL"));
        assert!(
            merged.contains("-edge-infra"),
            "--with-ga4gh-infra should upgrade the edge pin to edge-infra"
        );
        serde_yaml::from_str::<serde_yaml::Value>(&merged).expect("valid YAML");
    }

    #[test]
    fn beacon_only_compose_uses_monolith_with_beacon_enabled() {
        let raw = include_str!("../../../config/profiles/beacon-only.toml");
        let cfg = parse_config(raw).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("docker-compose.yml");
        generate_compose_file(&cfg, &fragments(), &out, &ComposeOptions::default()).unwrap();
        let merged = std::fs::read_to_string(&out).unwrap();
        assert!(merged.contains("ferrum-gateway:"));
        // Beacon alone: its own image since Ferrum v0.5.5 (ADR-044), no DRS in it.
        assert!(
            merged.contains("-beacon"),
            "beacon-only should pin the single-standard beacon image"
        );
        assert!(!merged.contains("-edge"));
        assert!(merged.contains("ghcr.io/synapticfour/ferrum"));
        assert!(
            merged.contains("FERRUM_SERVICES__ENABLE_BEACON"),
            "expected ENABLE_BEACON in compose"
        );
        // serde_yaml may emit true/false quoted or bare; require beacon true and drs false.
        let beacon_line = merged
            .lines()
            .find(|l| l.contains("FERRUM_SERVICES__ENABLE_BEACON"))
            .unwrap_or("");
        assert!(
            beacon_line.contains("true"),
            "beacon should be enabled, got: {beacon_line}"
        );
        assert!(!merged.contains("aai-broker"));
        assert!(!merged.contains("synapticfour/ferrum-beacon"));
        serde_yaml::from_str::<serde_yaml::Value>(&merged).expect("valid YAML");
    }

    #[test]
    fn disabled_services_are_omitted_from_enable_flags() {
        let raw = r#"
schema_version = 1

[lab]
name = "Beacon Only"
environment = "demo"

[auth]
provider = "local"

[services.beacon]
dataset_id = "ds1"
"#;
        let cfg = parse_config(raw).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("docker-compose.yml");
        generate_compose_file(&cfg, &fragments(), &out, &ComposeOptions::default()).unwrap();
        let merged = std::fs::read_to_string(&out).unwrap();
        assert!(merged.contains("ENABLE_BEACON"));
        let drs_line = merged
            .lines()
            .find(|l| l.contains("FERRUM_SERVICES__ENABLE_DRS"))
            .unwrap_or("");
        assert!(
            drs_line.contains("false"),
            "DRS should be disabled, got: {drs_line}"
        );
        assert!(!merged.contains("\n  drs:"));
        assert!(!merged.contains("\n  wes:"));
    }

    #[test]
    fn with_solum_merges_sidecar_and_ferrum_env() {
        let raw = r#"
schema_version = 1

[lab]
name = "With Solum"
environment = "demo"

[auth]
provider = "local"

[services.beacon]
dataset_id = "ds1"

[services.drs]

[solum]
enabled = true
default_subject = "patient-1"
default_purpose = "research"
"#;
        let cfg = parse_config(raw).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("docker-compose.yml");
        generate_compose_file(&cfg, &fragments(), &out, &ComposeOptions::default()).unwrap();
        let merged = std::fs::read_to_string(&out).unwrap();
        assert!(merged.contains("solum-sidecar"));
        assert!(merged.contains("FERRUM_SOLUM__BASE_URL"));
        assert!(merged.contains("FERRUM_SOLUM__DEFAULT_SUBJECT"));
        assert!(merged.contains("patient-1"));
        serde_yaml::from_str::<serde_yaml::Value>(&merged).expect("valid YAML");
    }

    #[test]
    fn with_bra_merges_workbench_and_ferrum_urls() {
        let raw = include_str!("../../../config/profiles/bra-companion.toml");
        let cfg = parse_config(raw).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("docker-compose.yml");
        generate_compose_file(&cfg, &fragments(), &out, &ComposeOptions::default()).unwrap();
        let merged = std::fs::read_to_string(&out).unwrap();
        assert!(merged.contains("FERRUM_DRS_URL"));
        assert!(merged.contains("FERRUM_WES_URL"));
        assert!(merged.contains("/ga4gh/drs/v1"));
        assert!(merged.contains("/ga4gh/wes/v1"));
        assert!(merged.contains("BRA_IMAGE"));
        assert!(
            !merged.contains("solum-sidecar"),
            "BRA companion is not a Solum combo SKU"
        );
        serde_yaml::from_str::<serde_yaml::Value>(&merged).expect("valid YAML");
    }

    #[test]
    fn legacy_per_service_still_emits_placeholder_beacon() {
        let raw = include_str!("../../../config/profiles/beacon-only.toml");
        let cfg = parse_config(raw).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("docker-compose.yml");
        generate_compose_file(
            &cfg,
            &fragments(),
            &out,
            &ComposeOptions {
                legacy_per_service: true,
                ..Default::default()
            },
        )
        .unwrap();
        let merged = std::fs::read_to_string(&out).unwrap();
        assert!(merged.contains("beacon:"));
        assert!(merged.contains("synapticfour/ferrum-beacon"));
    }

    #[test]
    fn s3_keys_are_env_placeholders_not_copied() {
        let raw = r#"
schema_version = 1

[lab]
name = "S3 Lab"
environment = "demo"

[auth]
provider = "none"

[services.drs]
storage_backend = "s3"

[services.drs.s3]
endpoint = "http://minio.internal:9000"
bucket = "genomes"
access_key = "SUPERSECRETKEY"
secret_key = "SUPERSECRETSECRET"
"#;
        let cfg = parse_config(raw).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("docker-compose.yml");
        generate_compose_file(&cfg, &fragments(), &out, &ComposeOptions::default()).unwrap();
        let merged = std::fs::read_to_string(&out).unwrap();
        assert!(merged.contains("${FERRUM_S3_ACCESS_KEY_ID}"));
        assert!(merged.contains("${FERRUM_S3_SECRET_ACCESS_KEY}"));
        assert!(!merged.contains("SUPERSECRETKEY"));
        assert!(!merged.contains("SUPERSECRETSECRET"));

        // Ferrum v0.5.0 needs a key directory for S3 (ADR-041), and it has to outlive the container.
        let doc: Value = serde_yaml::from_str(&merged).unwrap();
        let key = doc["services"]["ferrum-gateway"]["environment"]
            ["FERRUM_ENCRYPTION__CRYPT4GH_KEY_DIR"]
            .as_str()
            .unwrap();
        assert!(mounted(&doc, key), "{key}");
    }

    /// Is this path of the container a folder of the host?
    fn mounted(doc: &Value, path: &str) -> bool {
        doc["services"]["ferrum-gateway"]["volumes"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(|m| m["target"].as_str())
            .any(|t| Path::new(path).starts_with(t))
    }

    /// A node that loses database, files or key with its container is no node. Until Lab Kit
    /// 0.3 every profile did: the settings named folders of the host, and nothing mounted them.
    #[test]
    fn every_profile_keeps_its_data_outside_the_container() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/profiles");
        let mut seen = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let cfg = parse_config(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let text = render_compose_yaml(&cfg, &fragments(), &ComposeOptions::default()).unwrap();
            let doc: Value = serde_yaml::from_str(&text).unwrap();
            let gateway = &doc["services"]["ferrum-gateway"];
            if gateway["image"].is_null() {
                continue;
            }
            seen += 1;
            let env = &gateway["environment"];
            for key in [
                "FERRUM_STORAGE__BASE_PATH",
                "FERRUM_DATABASE__URL",
                "FERRUM_AFRICA__SQLITE_PATH",
                "FERRUM_AFRICA__OBJECTS_PATH",
                "FERRUM_ENCRYPTION__CRYPT4GH_KEY_DIR",
            ] {
                let Some(value) = env[key].as_str() else {
                    continue;
                };
                if value.starts_with("postgres") {
                    continue;
                }
                let value = value.trim_start_matches("sqlite:");
                assert!(mounted(&doc, value), "{}: {key}={value}", path.display());
            }
            assert!(
                env["FERRUM_DATABASE__URL"].is_string(),
                "{}",
                path.display()
            );
        }
        assert!(seen >= 8, "{seen}");
    }

    #[test]
    fn a_collection_of_the_institute_stays_where_it_is() {
        let doc: Value = serde_yaml::from_str(&compose_for(include_str!(
            "../../../config/profiles/full-elixir-node.toml"
        )))
        .unwrap();
        let gateway = &doc["services"]["ferrum-gateway"];
        assert_eq!(
            gateway["environment"]["FERRUM_STORAGE__BASE_PATH"].as_str(),
            Some("/srv/genomic-data")
        );
        assert_eq!(
            gateway["volumes"][1]["source"].as_str(),
            Some("/srv/genomic-data")
        );
        assert!(mounted(
            &doc,
            gateway["environment"]["FERRUM_ENCRYPTION__CRYPT4GH_KEY_DIR"]
                .as_str()
                .unwrap()
        ));
    }

    fn compose_for(toml: &str) -> String {
        let cfg = parse_config(toml).unwrap();
        render_compose_yaml(&cfg, &fragments(), &ComposeOptions::default()).unwrap()
    }

    const OIDC: &str = r#"
schema_version = 1
[lab]
name = "t"
environment = "demo"
[auth]
provider = "ls-login"
[auth.ls-login]
client_id = "c"
client_secret = "s"
issuer = "https://login.example.org/"
"#;

    #[test]
    fn trs_only_gets_postgres_and_no_sqlite_url() {
        let merged = compose_for(&format!("{OIDC}\n[services.trs]\n"));
        assert!(merged.contains("ferrum-db:"), "{merged}");
        assert!(merged.contains("postgres://ferrum:${FERRUM_DB_PASSWORD}@ferrum-db:5432/ferrum"));
        assert!(merged.contains("condition: service_healthy"));
        assert!(!merged.contains("sqlite:"), "{merged}");
        assert!(
            merged.contains("FERRUM_SERVICES__ENABLE_TRS: 'true'")
                || merged.contains("FERRUM_SERVICES__ENABLE_TRS: \"true\"")
        );
        let img = crate::default_ferrum_image_for(crate::FerrumImageVariant::select(
            &[ServiceId::Trs].into_iter().collect(),
            false,
            crate::standard_images_published(),
        ));
        assert!(merged.contains(&img), "{merged}");
    }

    #[test]
    fn drs_only_uses_drs_image_without_postgres() {
        let merged = compose_for(&format!("{OIDC}\n[services.drs]\n"));
        assert!(
            merged.contains(crate::default_ferrum_image_drs()),
            "{merged}"
        );
        assert!(!merged.contains("ferrum-db:"));
    }

    #[test]
    fn drs_wes_uses_compute_with_postgres() {
        let merged = compose_for(&format!("{OIDC}\n[services.drs]\n[services.wes]\n"));
        assert!(
            merged.contains(crate::default_ferrum_image_compute()),
            "{merged}"
        );
        assert!(merged.contains("ferrum-db:"));
    }
}

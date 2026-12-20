// SPDX-License-Identifier: Apache-2.0
//! Core configuration, service registry, and health aggregation for **Ferrum Lab Kit**.
//! No GA4GH business logic — wiring and operational state only.

#![forbid(unsafe_code)]

mod config;
mod error;
mod health;
mod profile;
mod registry;

pub use config::{
    is_oidc_secret_placeholder, oidc_client_secret_placeholder, resolve_oidc_client_secret,
    AuthProvider as AuthProviderKind, AuthSection, BackendSection, BeaconAccessLevel,
    BeaconServiceConfig, BraSection, ConformanceSection, DrsServiceConfig, ExternalSection,
    FerrumSection, Ga4ghInfraMode, Ga4ghInfraSection, HtsgetServiceConfig, KeycloakConfig,
    LabKitConfig, LabSection, LdapAuthConfig, LsLoginConfig, MetaSection, PosixNestedConfig,
    ProfileAfricaSection, ProfileAuthSection, ProfileNetworkSection, ProfileResourcesSection,
    ProfileServicesFlags, S3NestedConfig, ServicesSection, SlurmNestedConfig, SolumSection,
    TesServiceConfig, TrsServiceConfig, WesServiceConfig, KEYCLOAK_CLIENT_SECRET_ENV,
    LS_LOGIN_CLIENT_SECRET_ENV,
};
pub use error::CoreError;
pub use health::{service_info_path, HealthAggregator, ServiceHealth};
pub use profile::{
    bundled_profile_toml, is_archive_submitter, is_bra_enabled, is_co_deploy, is_federated_node,
    is_field_edge, is_solum_enabled, is_tls_enabled, load_named_config, load_profile_template,
    parse_config_or_profile, ProfileOverrides, ProfileTemplate,
};
pub use registry::{
    gateway_health, tes_slurm_config, ServiceId, ServiceRegistry, ServiceRegistryEntry,
};

use std::path::Path;

/// Load `lab-kit.toml` from disk.
pub fn load_config(path: impl AsRef<Path>) -> Result<LabKitConfig, CoreError> {
    let raw = std::fs::read_to_string(path.as_ref())?;
    parse_config(&raw)
}

/// Parse TOML configuration (canonical `lab-kit.toml` or profile template).
pub fn parse_config(raw: &str) -> Result<LabKitConfig, CoreError> {
    parse_config_or_profile(raw)
}

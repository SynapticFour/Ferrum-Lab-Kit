// SPDX-License-Identifier: Apache-2.0
use std::path::{Path, PathBuf};

use anyhow::Context;
use clap::{Parser, Subcommand};
use dialoguer::{theme::ColorfulTheme, Confirm, Input, MultiSelect, Select};
use lab_kit_auth::{local_token, LsLoginOidc, ROLES};
use lab_kit_core::{
    load_config, load_named_config, load_profile_template, oidc_client_secret_placeholder,
    AuthProviderKind, AuthSection, BeaconAccessLevel, BeaconServiceConfig, LabKitConfig,
    LabSection, LsLoginConfig, ProfileOverrides, ServiceRegistry, ServicesSection,
    LS_LOGIN_CLIENT_SECRET_ENV,
};
use lab_kit_deploy::{
    build_ferrum_image, generate_compose_file, generate_helm_values, generate_infra_secrets,
    generate_raspberry_pi_bundle, generate_systemd_units, render_compose_yaml,
    write_compose_sidecars, BuildImageOptions, ComposeOptions, FerrumImageVariant,
    RaspberryPiBundleOptions,
};
use lab_kit_ingest::{IngestClient, RegisterItem, RegisterRequest, UploadOptions};
use lab_kit_report::generate_reports;
use tracing_subscriber::EnvFilter;

mod adapters_check;
mod conformance_run;

#[derive(Parser)]
#[command(name = "lab-kit")]
#[command(about = "Ferrum Lab Kit — selective GA4GH deployment & integration")]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Interactive wizard — writes `lab-kit.toml`.
    Init {
        #[arg(short, long, default_value = "lab-kit.toml")]
        output: PathBuf,
        /// Deployment profile preset (e.g. field-edge).
        #[arg(long)]
        profile: Option<String>,
        /// Non-interactive mode (requires --profile for presets).
        #[arg(long)]
        non_interactive: bool,
        /// Expected RAM in GB (field-edge profile).
        #[arg(long)]
        ram_gb: Option<u32>,
        /// Data directory (field-edge profile).
        #[arg(long)]
        data_dir: Option<String>,
    },
    Generate {
        #[command(subcommand)]
        target: GenerateTarget,
    },
    /// Poll configured health endpoints.
    Status {
        #[arg(short, long, default_value = "lab-kit.toml")]
        config: PathBuf,
    },
    Conformance {
        #[command(subcommand)]
        action: ConformanceAction,
    },
    /// Verify compile-time link to SynapticFour/Ferrum (`ferrum-core`).
    Ferrum {
        #[command(subcommand)]
        action: FerrumAction,
    },
    /// Call Ferrum **`/api/v1/ingest/*`** (machine ingest). See Ferrum `docs/INGEST-LAB-KIT.md`.
    Ingest(IngestCmd),
    /// Print a token for a node without an identity provider, signed with its own secret.
    /// `export FERRUM_TOKEN="$(lab-kit token)"`
    Token {
        /// File with FERRUM_JWT_SECRET (install-edge.sh writes it).
        #[arg(long, default_value = ".env")]
        env_file: PathBuf,
        /// Who it is: uploaded files belong to this name.
        #[arg(long, env = "USER", default_value = "lab")]
        name: String,
        /// collector uploads, analyst reads and analyses, admin may do everything.
        #[arg(long, default_value = "collector", value_parser = ROLES)]
        role: String,
        /// How long it is valid, 24 hours at most.
        #[arg(long, default_value_t = 12)]
        hours: u64,
    },
    /// Optional MII Connect helpers (delegates to `ferrum mii ...`).
    Mii {
        #[command(subcommand)]
        action: MiiAction,
    },
    /// Activate a vendor-signed PDF license token (`flk1.` Ed25519).
    License {
        #[command(subcommand)]
        action: LicenseAction,
    },
    /// Probe configured POSIX/SQLite/SLURM adapters (does not run GA4GH services).
    Adapters {
        #[command(subcommand)]
        action: AdaptersAction,
    },
    /// Build a Ferrum gateway image (named variant, optional target platform).
    Build {
        #[command(subcommand)]
        target: BuildTarget,
    },
}

#[derive(Subcommand)]
enum LicenseAction {
    /// Hash a vendor-signed `FERRUM_LAB_KIT_LICENSE_KEY` into the activation file (PDF reports).
    Activate {
        #[arg(long)]
        expires: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum FerrumAction {
    /// Confirm `ferrum-core` resolves (git pin in `lab-kit-ferrum`).
    Check,
}

#[derive(Subcommand)]
enum MiiAction {
    /// Regenerate MII manifest from pinned packages (`ferrum mii sync-manifest`).
    SyncManifest {
        /// Path to Ferrum executable.
        #[arg(long, env = "FERRUM_BIN", default_value = "ferrum")]
        ferrum_bin: String,
        #[arg(long, default_value = "profiles/mii/sync-spec.json")]
        spec: PathBuf,
        #[arg(long, default_value = "profiles/mii/manifest.json")]
        output: PathBuf,
        #[arg(long, default_value = "profiles/mii/package-cache")]
        cache_dir: PathBuf,
        #[arg(long, default_value_t = false)]
        offline: bool,
    },
    /// Validate FHIR payload via Ferrum MII Connect (`ferrum mii validate`).
    Validate {
        /// Path to Ferrum executable.
        #[arg(long, env = "FERRUM_BIN", default_value = "ferrum")]
        ferrum_bin: String,
        #[arg(long)]
        input: PathBuf,
        #[arg(long, default_value = "profiles/mii/manifest.json")]
        manifest: PathBuf,
        #[arg(long)]
        modules: Option<String>,
        #[arg(long, default_value_t = false)]
        strict: bool,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long, default_value = "text")]
        format: String,
        #[arg(long)]
        config: Option<PathBuf>,
    },
}

#[derive(Parser)]
struct IngestCmd {
    #[command(flatten)]
    shared: IngestShared,
    #[command(subcommand)]
    action: IngestAction,
}

#[derive(Parser)]
struct IngestShared {
    #[arg(short, long, default_value = "lab-kit.toml")]
    config: PathBuf,
    /// ferrum-gateway base URL (overrides `FERRUM_GATEWAY_URL` and `[ferrum].gateway_url`).
    #[arg(long, env = "FERRUM_GATEWAY_URL")]
    gateway: Option<String>,
    /// Bearer token (overrides `FERRUM_TOKEN`). Omit on demo stacks without required auth.
    #[arg(long, env = "FERRUM_TOKEN")]
    token: Option<String>,
}

#[derive(Subcommand)]
enum IngestAction {
    /// `POST /api/v1/ingest/register` with a JSON body (see Ferrum ingest docs).
    Register {
        /// Path to JSON body (`client_request_id`, `items`, …).
        #[arg(long)]
        json: PathBuf,
    },
    /// Register a single URL reference (shorthand for `ingest register`).
    RegisterUrl {
        /// HTTPS (or other) URL Ferrum may fetch (SSRF-checked server-side).
        url: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        client_request_id: Option<String>,
    },
    /// `POST /api/v1/ingest/upload` (multipart).
    Upload {
        /// File to upload.
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        mime_type: Option<String>,
        #[arg(long)]
        encrypt: Option<bool>,
        #[arg(long)]
        expected_sha256: Option<String>,
        #[arg(long)]
        workspace_id: Option<String>,
        #[arg(long)]
        client_request_id: Option<String>,
    },
    /// `GET /api/v1/ingest/jobs/{job_id}`
    Job { job_id: String },
}

#[derive(Subcommand)]
enum GenerateTarget {
    Compose {
        #[arg(short, long, default_value = "lab-kit.toml")]
        config: PathBuf,
        #[arg(long, default_value = "deploy/docker-compose")]
        fragments: PathBuf,
        #[arg(short, long, default_value = "docker-compose.yml")]
        output: PathBuf,
        /// Merge ga4gh-infra stack (`infra.yml` + `co-deploy.yml`) even when `[ga4gh_infra]` is unset.
        #[arg(long)]
        with_ga4gh_infra: bool,
        /// Merge Solum sidecar (`solum.yml`) even when `[solum]` is unset.
        #[arg(long)]
        with_solum: bool,
        /// Merge BRA workbench (`bra.yml`) even when `[bra]` is unset. Bring BRA_IMAGE.
        #[arg(long)]
        with_bra: bool,
        /// Emit unpublished per-service image fragments instead of the monolith gateway.
        #[arg(long)]
        legacy_per_service: bool,
        /// Deploy exactly these GA4GH APIs (comma-separated: drs, htsget, wes, tes, beacon,
        /// trs), overriding `[services]` in the config. Lab Kit picks the smallest Ferrum
        /// image for them and adds Postgres when WES, TES or TRS is among them.
        #[arg(long)]
        services: Option<String>,
        /// Write merged compose to stdout instead of a file.
        #[arg(long, default_value_t = false)]
        stdout: bool,
    },
    Helm {
        #[arg(short, long, default_value = "lab-kit.toml")]
        config: PathBuf,
        #[arg(long, default_value = "generated/helm-values.yaml")]
        output: PathBuf,
        #[arg(long, default_value_t = false)]
        stdout: bool,
    },
    Systemd {
        #[arg(short, long, default_value = "lab-kit.toml")]
        config: PathBuf,
        #[arg(long, default_value = "generated/systemd")]
        output_dir: PathBuf,
    },
    /// Portable Raspberry Pi field-edge kit (compose + .env + install-on-pi.sh).
    #[command(visible_alias = "pi")]
    RaspberryPi {
        /// Existing lab-kit.toml (optional if --profile is set).
        #[arg(short, long)]
        config: Option<PathBuf>,
        /// Profile when --config is omitted (default: field-edge).
        #[arg(long, default_value = "field-edge")]
        profile: String,
        #[arg(long, default_value = "deploy/docker-compose")]
        fragments: PathBuf,
        /// Output directory for the kit (USB-stick friendly).
        #[arg(short, long, default_value = "pi-kit")]
        output: PathBuf,
        #[arg(long)]
        with_ga4gh_infra: bool,
        #[arg(long)]
        with_solum: bool,
        /// Board RAM in GB. Supported field board is 8 or more. Ferrum stays capped at 3072 MB.
        #[arg(long, default_value_t = 8)]
        ram_gb: u32,
        #[arg(long)]
        data_dir: Option<String>,
    },
    /// RSA PEMs + secrets.env for ga4gh-infra co-deploy (gitignored; requires openssl).
    InfraSecrets {
        #[arg(
            short,
            long,
            default_value = "deploy/docker-compose/ga4gh-infra-secrets"
        )]
        output: PathBuf,
        #[arg(long, default_value_t = false)]
        overwrite: bool,
    },
}

#[derive(Subcommand)]
enum AdaptersAction {
    /// Ping POSIX/SQLite and report SLURM/S3/Nextflow configuration (no job submit).
    Check {
        #[arg(short, long, default_value = "lab-kit.toml")]
        config: PathBuf,
    },
}

#[derive(Subcommand)]
enum BuildTarget {
    /// Build `ghcr.io/synapticfour/ferrum` locally (named variant + optional `--platform`).
    Image {
        #[arg(short, long)]
        config: Option<PathBuf>,
        /// `auto` (from --config), `full`, `edge`, or `edge-infra`.
        #[arg(long, default_value = "auto")]
        variant: String,
        /// Docker platform, e.g. `linux/arm64` or `linux/amd64`.
        #[arg(long)]
        platform: Option<String>,
        /// Existing Ferrum checkout (otherwise clone the pinned SHA into cache).
        #[arg(long)]
        ferrum_src: Option<PathBuf>,
        /// Image tag (default: `ferrum:lab-kit-<variant>`).
        #[arg(long)]
        tag: Option<String>,
        /// Override cargo features (comma-separated; implies --no-default-features).
        #[arg(long)]
        features: Option<String>,
        #[arg(long, default_value_t = false)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum ConformanceAction {
    /// Run HelixTest (expects `helixtest` on PATH or set HELIXTEST_BIN).
    Run {
        #[arg(short, long, default_value = "lab-kit.toml")]
        config: PathBuf,
    },
    /// Build JSON (+ PDF if licensed) from HelixTest JSON output.
    Report {
        #[arg(long)]
        helixtest_json: PathBuf,
        #[arg(long, default_value = "reports/conformance")]
        out_dir: PathBuf,
        #[arg(short, long, default_value = "lab-kit.toml")]
        config: PathBuf,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .init();

    let cli = Cli::parse();
    match cli.command {
        Command::Init {
            output,
            profile,
            non_interactive,
            ram_gb,
            data_dir,
        } => {
            if non_interactive {
                init_non_interactive(&output, profile.as_deref(), ram_gb, data_dir).await?;
            } else {
                init_wizard(&output, profile.as_deref()).await?;
            }
        }
        Command::Generate { target } => match target {
            GenerateTarget::Compose {
                config,
                fragments,
                output,
                with_ga4gh_infra,
                with_solum,
                with_bra,
                legacy_per_service,
                services,
                stdout,
            } => {
                let mut cfg =
                    load_config(&config).with_context(|| format!("load {}", config.display()))?;
                if let Some(list) = services.as_deref() {
                    cfg.services
                        .restrict_to(list)
                        .map_err(|e| anyhow::anyhow!("--services: {e}"))?;
                }
                let variant = FerrumImageVariant::select(
                    &lab_kit_deploy::deployed_standards(&cfg),
                    with_ga4gh_infra || lab_kit_core::is_co_deploy(&cfg),
                    lab_kit_deploy::standard_images_published(),
                );
                tracing::info!(
                    variant = variant.as_str(),
                    image = %lab_kit_deploy::default_ferrum_image_for(variant),
                    "Ferrum image for the selected APIs"
                );
                let options = ComposeOptions {
                    with_ga4gh_infra,
                    with_solum,
                    with_bra,
                    legacy_per_service,
                };
                if stdout {
                    let yaml = render_compose_yaml(&cfg, &fragments, &options)?;
                    print!("{yaml}");
                    write_compose_sidecars(&cfg, Path::new("docker-compose.yml"))?;
                    tracing::info!(
                        "wrote external-upstreams.yaml / proxy-traefik-dynamic.yaml next to ./docker-compose.yml if needed"
                    );
                } else {
                    generate_compose_file(&cfg, &fragments, &output, &options)?;
                    tracing::info!(path = %output.display(), "wrote compose file");
                }
            }
            GenerateTarget::Helm {
                config,
                output,
                stdout,
            } => {
                let cfg =
                    load_config(&config).with_context(|| format!("load {}", config.display()))?;
                if stdout {
                    let tmp = tempfile::tempdir()?;
                    let p = tmp.path().join("values.yaml");
                    generate_helm_values(&cfg, &p)?;
                    print!("{}", std::fs::read_to_string(&p)?);
                } else {
                    generate_helm_values(&cfg, &output)?;
                    tracing::info!(path = %output.display(), "wrote helm values");
                }
            }
            GenerateTarget::Systemd { config, output_dir } => {
                let cfg =
                    load_config(&config).with_context(|| format!("load {}", config.display()))?;
                generate_systemd_units(&cfg, &output_dir)?;
                tracing::info!(dir = %output_dir.display(), "wrote systemd units");
            }
            GenerateTarget::RaspberryPi {
                config,
                profile,
                fragments,
                output,
                with_ga4gh_infra,
                with_solum,
                ram_gb,
                data_dir,
            } => {
                if ram_gb < 8 {
                    anyhow::bail!(
                        "supported field board is Raspberry Pi 5 with 8 GB RAM or more (got {ram_gb} GB)"
                    );
                }
                let data = data_dir.clone().unwrap_or_else(|| "~/.ferrum".into());
                let mut cfg = resolve_pi_config(config.as_ref(), &profile, ram_gb, data_dir)?;
                if with_ga4gh_infra && !lab_kit_core::is_co_deploy(&cfg) {
                    cfg.ga4gh_infra = Some(lab_kit_core::Ga4ghInfraSection {
                        enabled: true,
                        mode: lab_kit_core::Ga4ghInfraMode::CoDeploy,
                        africa: true,
                        ..Default::default()
                    });
                }
                if with_solum && !lab_kit_core::is_solum_enabled(&cfg) {
                    cfg.solum = Some(lab_kit_core::SolumSection {
                        enabled: true,
                        ..Default::default()
                    });
                }
                let compose = ComposeOptions {
                    with_ga4gh_infra: with_ga4gh_infra || lab_kit_core::is_co_deploy(&cfg),
                    with_solum: with_solum || lab_kit_core::is_solum_enabled(&cfg),
                    with_bra: lab_kit_core::is_bra_enabled(&cfg),
                    legacy_per_service: false,
                };
                let opts = RaspberryPiBundleOptions {
                    compose,
                    data_dir: data,
                    ram_gb,
                };
                generate_raspberry_pi_bundle(&cfg, &fragments, &output, &opts)?;
                println!(
                    "Wrote Raspberry Pi kit to {} — copy to the Pi and run ./install-on-pi.sh",
                    output.display()
                );
            }
            GenerateTarget::InfraSecrets { output, overwrite } => {
                generate_infra_secrets(&output, overwrite)?;
                println!(
                    "Wrote ga4gh-infra secrets to {} — merge secrets.env into .env (do not commit)",
                    output.display()
                );
            }
        },
        Command::Status { config } => {
            let cfg = load_config(&config).with_context(|| format!("load {}", config.display()))?;
            let reg = ServiceRegistry::from_config(&cfg);
            let health = lab_kit_core::HealthAggregator::poll(&reg).await?;
            println!("{:<10} {:<6} URL", "SERVICE", "OK");
            for h in &health {
                println!(
                    "{:<10} {:<6} {}",
                    h.service,
                    if h.ok { "yes" } else { "no" },
                    h.url
                );
                if let Some(err) = &h.error {
                    println!("           {err}");
                }
            }
            // A post-start check: scripts and CI read the exit code.
            let down = health.iter().filter(|h| !h.ok).count();
            if down > 0 {
                anyhow::bail!("{down} of {} checks failed", health.len());
            }
        }
        Command::Conformance { action } => match action {
            ConformanceAction::Run { config } => {
                let cfg =
                    load_config(&config).with_context(|| format!("load {}", config.display()))?;
                let bin = std::env::var("HELIXTEST_BIN").unwrap_or_else(|_| "helixtest".into());
                let timeout = cfg
                    .conformance
                    .as_ref()
                    .map(|c| c.helixtest_timeout_seconds)
                    .unwrap_or(120);
                let enabled: Vec<_> = lab_kit_core::ServiceRegistry::from_config(&cfg)
                    .enabled_ids()
                    .map(|id| id.to_string())
                    .collect();
                let extra = conformance_run::helix_test_command_args(&enabled);
                tracing::info!(%bin, timeout, args = ?extra, "invoke HelixTest");
                let mut cmd = tokio::process::Command::new(&bin);
                cmd.args(&extra);
                cmd.env("HELIXTEST_TIMEOUT_SECS", timeout.to_string());
                if let Some(u) = cfg.ferrum.gateway_url.as_ref() {
                    cmd.env("FERRUM_GATEWAY_URL", u.as_str());
                    cmd.env("HELIXTEST_BASE_URL", u.as_str());
                }
                if !enabled.is_empty() {
                    cmd.env("HELIXTEST_SERVICES", enabled.join(","));
                }
                let mut child = cmd.spawn().with_context(|| {
                    format!("could not run {bin} — install HelixTest or set HELIXTEST_BIN")
                })?;
                let status = tokio::time::timeout(
                    std::time::Duration::from_secs(timeout as u64),
                    child.wait(),
                )
                .await;
                match status {
                    Ok(Ok(s)) if s.success() => {}
                    Ok(Ok(s)) => anyhow::bail!("HelixTest exited with {s}"),
                    Ok(Err(e)) => anyhow::bail!("HelixTest wait failed: {e}"),
                    Err(_) => {
                        let _ = child.start_kill();
                        anyhow::bail!(
                            "HelixTest exceeded {timeout}s — killed. Passing no args is not a pass."
                        );
                    }
                }
            }
            ConformanceAction::Report {
                helixtest_json,
                out_dir,
                config,
            } => {
                let cfg =
                    load_config(&config).with_context(|| format!("load {}", config.display()))?;
                generate_reports(&helixtest_json, &out_dir, &cfg.lab.name)?;
                tracing::info!(dir = %out_dir.display(), "conformance reports generated");
            }
        },
        Command::Ferrum { action } => {
            match action {
                FerrumAction::Check => {
                    let report =
                        lab_kit_ferrum::ferrum_core_link_check().map_err(|e| anyhow::anyhow!(e))?;
                    println!("{report}");
                    println!("Keep in sync: config/ci/ferrum-revision.txt and config/ci/ferrum-image.txt");
                    println!(
                    "Runtime GA4GH is the Ferrum image, not lab-kit-adapters. Probe backends with `lab-kit adapters check`."
                );
                }
            }
        }
        Command::Ingest(cmd) => run_ingest(cmd).await?,
        Command::Token {
            env_file,
            name,
            role,
            hours,
        } => {
            let text = std::fs::read_to_string(&env_file)
                .with_context(|| format!("read {}", env_file.display()))?;
            let secret = text
                .lines()
                .rev()
                .find_map(|l| l.strip_prefix("FERRUM_JWT_SECRET="))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .with_context(|| {
                    format!(
                        "no FERRUM_JWT_SECRET in {}. With ga4gh-infra people sign in there instead",
                        env_file.display()
                    )
                })?;
            println!("{}", local_token(secret, &name, &role, hours)?);
        }
        Command::Mii { action } => run_mii(action)?,
        Command::License { action } => run_license(action)?,
        Command::Adapters { action } => match action {
            AdaptersAction::Check { config } => {
                let cfg =
                    load_config(&config).with_context(|| format!("load {}", config.display()))?;
                adapters_check::run_adapters_check(&cfg).await?;
            }
        },
        Command::Build { target } => match target {
            BuildTarget::Image {
                config,
                variant,
                platform,
                ferrum_src,
                tag,
                features,
                dry_run,
            } => {
                let resolved = resolve_build_variant(config.as_deref(), &variant)?;
                let tag = tag.unwrap_or_else(|| BuildImageOptions::tag_for(resolved));
                let built = build_ferrum_image(&BuildImageOptions {
                    variant: resolved,
                    features,
                    platform,
                    ferrum_src,
                    tag: tag.clone(),
                    dry_run,
                })?;
                println!("image: {built}");
                println!(
                    "Use it with: FERRUM_IMAGE={built} docker compose -f docker-compose.yml up -d"
                );
                if dry_run {
                    tracing::info!("dry-run: docker was not invoked");
                }
            }
        },
    }
    Ok(())
}

fn run_license(action: LicenseAction) -> anyhow::Result<()> {
    match action {
        LicenseAction::Activate { expires, file } => {
            let key = std::env::var(lab_kit_report::LICENSE_KEY_ENV).with_context(|| {
                format!(
                    "set {} to a vendor-signed flk1.<payload>.<sig> token",
                    lab_kit_report::LICENSE_KEY_ENV
                )
            })?;
            let path = file.unwrap_or_else(lab_kit_report::default_license_file);
            let exp = match expires {
                Some(s) => Some(
                    chrono::DateTime::parse_from_rfc3339(&s)
                        .with_context(|| "expires must be RFC3339")?
                        .with_timezone(&chrono::Utc),
                ),
                None => None,
            };
            lab_kit_report::activate_license(&key, &path, exp)?;
            println!("Activated license at {}", path.display());
        }
    }
    Ok(())
}

fn run_mii(action: MiiAction) -> anyhow::Result<()> {
    match action {
        MiiAction::SyncManifest {
            ferrum_bin,
            spec,
            output,
            cache_dir,
            offline,
        } => {
            let mut cmd = std::process::Command::new(&ferrum_bin);
            cmd.arg("mii")
                .arg("sync-manifest")
                .arg("--spec")
                .arg(&spec)
                .arg("--output")
                .arg(&output)
                .arg("--cache-dir")
                .arg(&cache_dir);
            if offline {
                cmd.arg("--offline");
            }
            let status = cmd
                .status()
                .with_context(|| format!("could not run {ferrum_bin} for `mii sync-manifest`"))?;
            if !status.success() {
                anyhow::bail!("`{ferrum_bin} mii sync-manifest` exited with {status}");
            }
        }
        MiiAction::Validate {
            ferrum_bin,
            input,
            manifest,
            modules,
            strict,
            output,
            format,
            config,
        } => {
            let mut cmd = std::process::Command::new(&ferrum_bin);
            cmd.arg("mii")
                .arg("validate")
                .arg("--input")
                .arg(&input)
                .arg("--manifest")
                .arg(&manifest)
                .arg("--format")
                .arg(&format);
            if let Some(m) = modules {
                cmd.arg("--modules").arg(m);
            }
            if strict {
                cmd.arg("--strict");
            }
            if let Some(out) = output {
                cmd.arg("--output").arg(out);
            }
            if let Some(cfg) = config {
                cmd.arg("--config").arg(cfg);
            }
            let status = cmd
                .status()
                .with_context(|| format!("could not run {ferrum_bin} for `mii validate`"))?;
            if !status.success() {
                anyhow::bail!("`{ferrum_bin} mii validate` exited with {status}");
            }
        }
    }
    Ok(())
}

fn resolve_gateway_url(flag: Option<String>, cfg: Option<&LabKitConfig>) -> anyhow::Result<String> {
    if let Some(u) = flag.filter(|s| !s.is_empty()) {
        return Ok(u);
    }
    if let Ok(u) = std::env::var("FERRUM_GATEWAY_URL") {
        if !u.is_empty() {
            return Ok(u);
        }
    }
    if let Some(c) = cfg {
        if let Some(u) = c.ferrum.gateway_url.as_ref() {
            return Ok(u.to_string());
        }
    }
    anyhow::bail!(
        "set --gateway, environment FERRUM_GATEWAY_URL, or [ferrum].gateway_url in lab-kit.toml"
    );
}

fn resolve_token(flag: Option<String>) -> Option<String> {
    flag.filter(|s| !s.is_empty())
        .or_else(|| std::env::var("FERRUM_TOKEN").ok().filter(|s| !s.is_empty()))
}

fn resolve_build_variant(
    config: Option<&Path>,
    variant: &str,
) -> anyhow::Result<FerrumImageVariant> {
    let v = variant.trim();
    if v.eq_ignore_ascii_case("auto") {
        let path = config
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("lab-kit.toml"));
        if !path.is_file() {
            anyhow::bail!(
                "--variant auto needs {} (or pass --variant {})",
                path.display(),
                variant_names()
            );
        }
        let cfg = load_config(&path).with_context(|| format!("load {}", path.display()))?;
        return Ok(FerrumImageVariant::from_config(&cfg));
    }
    FerrumImageVariant::parse(v)
        .ok_or_else(|| anyhow::anyhow!("unknown --variant {v} (expected auto|{})", variant_names()))
}

fn variant_names() -> String {
    FerrumImageVariant::ALL
        .iter()
        .map(|v| v.as_str())
        .collect::<Vec<_>>()
        .join("|")
}

async fn run_ingest(cmd: IngestCmd) -> anyhow::Result<()> {
    let have_gateway_hint = cmd.shared.gateway.as_ref().is_some_and(|s| !s.is_empty())
        || std::env::var("FERRUM_GATEWAY_URL")
            .ok()
            .is_some_and(|s| !s.is_empty());

    let cfg = match load_config(&cmd.shared.config) {
        Ok(c) => Some(c),
        Err(e) => {
            if have_gateway_hint {
                None
            } else {
                return Err(e).with_context(|| format!("load {}", cmd.shared.config.display()));
            }
        }
    };

    let base = resolve_gateway_url(cmd.shared.gateway.clone(), cfg.as_ref())
        .context("could not resolve ferrum-gateway base URL")?;
    let token = resolve_token(cmd.shared.token.clone());
    let client = IngestClient::new(&base, token).context("build ingest client")?;

    match cmd.action {
        IngestAction::Register { json } => {
            let raw = std::fs::read_to_string(&json)
                .with_context(|| format!("read {}", json.display()))?;
            let body: RegisterRequest =
                serde_json::from_str(&raw).context("parse register JSON body")?;
            let job = client.register(&body).await?;
            println!("{}", serde_json::to_string_pretty(&job)?);
        }
        IngestAction::RegisterUrl {
            url,
            name,
            client_request_id,
        } => {
            let body = RegisterRequest {
                client_request_id,
                workspace_id: None,
                items: vec![RegisterItem::Url {
                    url,
                    name,
                    mime_type: None,
                    derived_from: None,
                }],
            };
            let job = client.register(&body).await?;
            println!("{}", serde_json::to_string_pretty(&job)?);
        }
        IngestAction::Upload {
            file,
            name,
            mime_type,
            encrypt,
            expected_sha256,
            workspace_id,
            client_request_id,
        } => {
            let opts = UploadOptions {
                name,
                mime_type,
                encrypt,
                expected_sha256,
                workspace_id,
                client_request_id,
            };
            let job = client.upload_path(&file, opts).await?;
            println!("{}", serde_json::to_string_pretty(&job)?);
        }
        IngestAction::Job { job_id } => {
            let job = client.get_job(&job_id).await?;
            println!("{}", serde_json::to_string_pretty(&job)?);
        }
    }
    Ok(())
}

async fn init_non_interactive(
    output: &Path,
    profile: Option<&str>,
    ram_gb: Option<u32>,
    data_dir: Option<String>,
) -> anyhow::Result<()> {
    let name = profile.ok_or_else(|| anyhow::anyhow!("--non-interactive requires --profile"))?;
    const NON_INTERACTIVE_PROFILES: &[&str] = &[
        "field-edge",
        "field-edge+infra",
        "field-edge+solum",
        "field-edge+infra+solum",
        "institute",
        "bra-companion",
        "archive-submitter",
        "federated-node",
    ];
    if !NON_INTERACTIVE_PROFILES.contains(&name) {
        anyhow::bail!(
            "--non-interactive requires --profile field-edge, field-edge+infra, field-edge+solum, field-edge+infra+solum, institute, bra-companion, archive-submitter, or federated-node (got {name})"
        );
    }

    let template = load_profile_template(name).context("load profile template")?;
    let field_edge = name.starts_with("field-edge");
    let ram = ram_gb.unwrap_or(if field_edge { 8 } else { 4 });
    if field_edge && ram < 8 {
        anyhow::bail!(
            "field-edge expects the supported field board: Raspberry Pi 5, 8 GB RAM or more (got {ram} GB)"
        );
    }
    // On field-edge, Ferrum's share of the 8 GB board stays 3072 MB so Solum and ga4gh-infra fit.
    let max_memory_mb = if field_edge {
        3072
    } else {
        ram.saturating_mul(768)
    };
    let data = data_dir.unwrap_or_else(|| "~/.ferrum".into());

    let (lab_name, dataset_id) = match name {
        "institute" | "bra-companion" => ("Institute Lab", "institute-cohort-001"),
        "archive-submitter" => ("Archive submitter", "archive-cohort-001"),
        "federated-node" => ("Federated node", "federated-cohort-001"),
        _ => ("Field Lab", "field-cohort-001"),
    };

    let environment = if name.starts_with("field-edge") || name == "archive-submitter" {
        "field"
    } else {
        "production"
    };
    let cfg = template.into_lab_kit_config(
        lab_name,
        environment,
        dataset_id,
        ProfileOverrides {
            max_memory_mb: Some(max_memory_mb),
            data_dir: Some(data),
            ..Default::default()
        },
    )?;

    write_config(output, &cfg)?;
    Ok(())
}

fn resolve_pi_config(
    config: Option<&PathBuf>,
    profile: &str,
    ram_gb: u32,
    data_dir: Option<String>,
) -> anyhow::Result<LabKitConfig> {
    if let Some(path) = config {
        return load_config(path).with_context(|| format!("load {}", path.display()));
    }

    const PI_PROFILES: &[&str] = &[
        "field-edge",
        "field-edge+infra",
        "field-edge+solum",
        "field-edge+infra+solum",
    ];
    if !PI_PROFILES.contains(&profile) {
        anyhow::bail!(
            "raspberry-pi kit profile must be one of {}; got {profile}",
            PI_PROFILES.join(", ")
        );
    }

    if ram_gb < 8 {
        anyhow::bail!(
            "supported field board is Raspberry Pi 5 with 8 GB RAM or more (got {ram_gb} GB)"
        );
    }
    let template = load_profile_template(profile).context("load profile template")?;
    let max_memory_mb = 3072u32;
    let data = data_dir.unwrap_or_else(|| "~/.ferrum".into());
    template
        .into_lab_kit_config(
            "Field Lab",
            "production",
            "field-cohort-001",
            ProfileOverrides {
                max_memory_mb: Some(max_memory_mb),
                data_dir: Some(data),
                ..Default::default()
            },
        )
        .context("expand profile to lab-kit.toml")
}

/// Prompt for OIDC client_id only; never write a real client_secret to disk.
fn prompt_ls_login(theme: &ColorfulTheme, issuer: &str) -> anyhow::Result<LsLoginConfig> {
    let client_id: String = Input::with_theme(theme)
        .with_prompt("OIDC client_id")
        .interact_text()?;
    println!(
        "OIDC client_secret is not stored in lab-kit.toml. Export {LS_LOGIN_CLIENT_SECRET_ENV} before starting Ferrum."
    );
    Ok(LsLoginConfig {
        client_id,
        client_secret: oidc_client_secret_placeholder(),
        issuer: issuer.to_string(),
        redirect_uri: None,
        scopes: LsLoginOidc::default_scopes()
            .into_iter()
            .map(String::from)
            .collect(),
    })
}

fn write_config(output: &Path, cfg: &LabKitConfig) -> anyhow::Result<()> {
    cfg.validate()?;
    let toml = toml::to_string_pretty(cfg)?;
    std::fs::write(output, toml)?;
    println!("Wrote {}", output.display());
    Ok(())
}

async fn init_wizard(output: &Path, preset: Option<&str>) -> anyhow::Result<()> {
    let theme = ColorfulTheme::default();

    let profile_idx = if let Some(p) = preset {
        match p {
            "standard" => 0,
            "elixir-node" => 1,
            "gdi-national-node" => 2,
            "field-edge" => 3,
            "field-edge+infra" => 4,
            "field-edge+solum" => 5,
            "field-edge+infra+solum" => 6,
            "institute" => 7,
            "bra-companion" => 8,
            "archive-submitter" => 9,
            "federated-node" => 10,
            "custom" => 11,
            other => anyhow::bail!("unknown profile preset: {other}"),
        }
    } else {
        Select::with_theme(&theme)
            .with_prompt("Select deployment profile")
            .items([
                "Standard (server/cloud)",
                "ELIXIR Node candidate",
                "GDI National Node",
                "Field / Edge (Raspberry Pi, laptop, offline-capable)",
                "Field / Edge + ga4gh-infra (co-deploy auth plane)",
                "Field / Edge + Solum (consent companion)",
                "Field / Edge + ga4gh-infra + Solum",
                "Institute node + ga4gh-infra (co-deploy)",
                "Institute DRS/WES + BRA workbench (companion, not a second archive)",
                "Archive submitter (edge + Metadata Store, no WES/TES; no EGA upload)",
                "Federated node (Beacon+DRS+infra+TLS; not EGA/GDI membership)",
                "Custom",
            ])
            .default(0)
            .interact()?
    };

    if profile_idx == 3 {
        return init_field_edge_wizard(output, &theme, "field-edge").await;
    }

    if profile_idx == 4 {
        return init_field_edge_wizard(output, &theme, "field-edge+infra").await;
    }

    if profile_idx == 5 {
        return init_field_edge_wizard(output, &theme, "field-edge+solum").await;
    }

    if profile_idx == 6 {
        return init_field_edge_wizard(output, &theme, "field-edge+infra+solum").await;
    }

    if profile_idx == 7 {
        return init_institute_wizard(output, &theme).await;
    }

    if profile_idx == 1 {
        let mut cfg =
            load_named_config("full-elixir-node").context("load full-elixir-node profile")?;
        customize_lab_name(&theme, &mut cfg.lab)?;
        write_config(output, &cfg)?;
        return Ok(());
    }

    if profile_idx == 2 {
        let mut cfg =
            load_named_config("gdi-national-node").context("load gdi-national-node profile")?;
        customize_lab_name(&theme, &mut cfg.lab)?;
        write_config(output, &cfg)?;
        return Ok(());
    }

    if profile_idx == 8 {
        let mut cfg = load_named_config("bra-companion").context("load bra-companion profile")?;
        customize_lab_name(&theme, &mut cfg.lab)?;
        write_config(output, &cfg)?;
        return Ok(());
    }

    if profile_idx == 9 {
        return init_field_edge_wizard(output, &theme, "archive-submitter").await;
    }

    if profile_idx == 10 {
        let mut cfg = load_named_config("federated-node").context("load federated-node profile")?;
        customize_lab_name(&theme, &mut cfg.lab)?;
        write_config(output, &cfg)?;
        return Ok(());
    }

    if profile_idx == 11 {
        return init_custom_wizard(output, &theme).await;
    }

    // Standard (server/cloud): LS Login + Beacon by default.
    init_standard_wizard(output, &theme).await
}

fn customize_lab_name(theme: &ColorfulTheme, lab: &mut LabSection) -> anyhow::Result<()> {
    let name: String = Input::with_theme(theme)
        .with_prompt("Lab / institute name")
        .default(lab.name.clone())
        .interact_text()?;
    lab.name = name;
    Ok(())
}

async fn init_field_edge_wizard(
    output: &Path,
    theme: &ColorfulTheme,
    profile_name: &str,
) -> anyhow::Result<()> {
    let template = load_profile_template(profile_name)
        .with_context(|| format!("load {profile_name} profile"))?;

    let service_labels = vec![
        "Beacon v2 (required)",
        "DRS (required)",
        "htsget (optional)",
        "WES/TES (optional, requires local compute)",
    ];
    let defaults = vec![true, true, false, false];
    let chosen = MultiSelect::with_theme(theme)
        .with_prompt("What services do you need?")
        .items(&service_labels)
        .defaults(&defaults)
        .interact()?;

    let enable_htsget = chosen.contains(&2);
    let enable_wes_tes = chosen.contains(&3);

    let auth_idx = Select::with_theme(theme)
        .with_prompt("Authentication mode?")
        .items([
            "Local (offline-capable, no external IdP)",
            "LS Login / ELIXIR AAI (requires internet)",
        ])
        .default(0)
        .interact()?;

    let ls_login = if auth_idx == 1 {
        Some(prompt_ls_login(
            theme,
            "https://login.elixir-czech.org/oidc/",
        )?)
    } else {
        None
    };

    let ram_gb: u32 = Input::with_theme(theme)
        .with_prompt("Edge board RAM (GB)? Supported field board is Raspberry Pi 5 with 8")
        .default(8)
        .interact_text()?;
    if ram_gb < 8 {
        anyhow::bail!(
            "supported field board is Raspberry Pi 5 with 8 GB RAM or more (got {ram_gb} GB)"
        );
    }
    let max_memory_mb = 3072u32;

    let data_dir: String = Input::with_theme(theme)
        .with_prompt("Data directory?")
        .default("~/.ferrum".into())
        .interact_text()?;

    let name: String = Input::with_theme(theme)
        .with_prompt("Lab / institute name")
        .default("Field Lab".into())
        .interact_text()?;

    let dataset_id: String = Input::with_theme(theme)
        .with_prompt("Beacon dataset_id")
        .default("field-cohort-001".into())
        .interact_text()?;

    let mut overrides = ProfileOverrides {
        max_memory_mb: Some(max_memory_mb),
        data_dir: Some(data_dir),
        enable_htsget,
        enable_wes: enable_wes_tes,
        enable_tes: enable_wes_tes,
        ls_login,
        ..Default::default()
    };
    overrides.enable_beacon = true;
    overrides.enable_drs = true;

    let cfg = template.into_lab_kit_config(&name, "production", &dataset_id, overrides)?;
    write_config(output, &cfg)?;
    Ok(())
}

async fn init_institute_wizard(output: &Path, theme: &ColorfulTheme) -> anyhow::Result<()> {
    let template = load_profile_template("institute").context("load institute profile")?;

    let name: String = Input::with_theme(theme)
        .with_prompt("Lab / institute name")
        .default("Institute Lab".into())
        .interact_text()?;

    let dataset_id: String = Input::with_theme(theme)
        .with_prompt("Beacon dataset_id")
        .default("institute-cohort-001".into())
        .interact_text()?;

    let data_dir: String = Input::with_theme(theme)
        .with_prompt("Data directory?")
        .default("/srv/ferrum".into())
        .interact_text()?;

    let cfg = template.into_lab_kit_config(
        &name,
        "production",
        &dataset_id,
        ProfileOverrides {
            data_dir: Some(data_dir),
            enable_beacon: true,
            enable_drs: true,
            enable_htsget: true,
            enable_wes: true,
            enable_tes: true,
            enable_trs: true,
            ..Default::default()
        },
    )?;
    write_config(output, &cfg)?;
    Ok(())
}

async fn init_standard_wizard(output: &Path, theme: &ColorfulTheme) -> anyhow::Result<()> {
    let name: String = Input::with_theme(theme)
        .with_prompt("Lab / institute name")
        .interact_text()?;
    let environment: String = Input::with_theme(theme)
        .with_prompt("Environment")
        .default("production".into())
        .interact_text()?;

    let ls_login = prompt_ls_login(theme, "https://login.elixir-czech.org/oidc/")?;

    let dataset_id: String = Input::with_theme(theme)
        .with_prompt("Beacon dataset_id")
        .interact_text()?;

    let cfg = LabKitConfig {
        schema_version: 1,
        lab: LabSection {
            name,
            contact: None,
            environment,
        },
        auth: AuthSection {
            provider: AuthProviderKind::LsLogin,
            ls_login: Some(ls_login),
            keycloak: None,
            ldap: None,
        },
        services: ServicesSection {
            beacon: Some(BeaconServiceConfig {
                external_url: None,
                dataset_id,
                access_level: BeaconAccessLevel::Registered,
            }),
            ..Default::default()
        },
        external: Default::default(),
        ferrum: Default::default(),
        meta: None,
        backend: None,
        africa: None,
        network: None,
        resources: None,
        conformance: None,
        ga4gh_infra: None,
        solum: None,
        bra: None,
    };
    write_config(output, &cfg)?;
    Ok(())
}

async fn init_custom_wizard(output: &Path, theme: &ColorfulTheme) -> anyhow::Result<()> {
    let name: String = Input::with_theme(theme)
        .with_prompt("Lab / institute name")
        .interact_text()?;
    let contact: String = Input::with_theme(theme)
        .with_prompt("Contact email (optional)")
        .allow_empty(true)
        .interact_text()?;
    let environment: String = Input::with_theme(theme)
        .with_prompt("Environment")
        .default("production".into())
        .interact_text()?;

    let auth_idx = Select::with_theme(theme)
        .with_prompt("Authentication provider")
        .items(["ls-login (ELIXIR LS Login)", "none (demo only)"])
        .default(0)
        .interact()?;

    let (auth_section, ls_login) = if auth_idx == 0 {
        let issuer: String = Input::with_theme(theme)
            .with_prompt("Issuer base URL")
            .default("https://login.elixir-czech.org/oidc/".into())
            .interact_text()?;
        let ls = prompt_ls_login(theme, &issuer)?;
        (
            AuthSection {
                provider: AuthProviderKind::LsLogin,
                ls_login: Some(ls),
                keycloak: None,
                ldap: None,
            },
            true,
        )
    } else {
        (
            AuthSection {
                provider: AuthProviderKind::None,
                ls_login: None,
                keycloak: None,
                ldap: None,
            },
            false,
        )
    };

    let service_labels = vec!["Beacon v2", "DRS", "WES", "TES", "TRS", "htsget"];
    let defaults = vec![true, false, false, false, false, false];
    let chosen = MultiSelect::with_theme(theme)
        .with_prompt("Which GA4GH services should Lab Kit deploy?")
        .items(&service_labels)
        .defaults(&defaults)
        .interact()?;

    let mut services = ServicesSection::default();
    for i in chosen {
        match i {
            0 => {
                let dataset_id: String = Input::with_theme(theme)
                    .with_prompt("Beacon dataset_id")
                    .interact_text()?;
                services.beacon = Some(BeaconServiceConfig {
                    external_url: None,
                    dataset_id,
                    access_level: BeaconAccessLevel::Registered,
                });
            }
            1 => services.drs = Some(Default::default()),
            2 => services.wes = Some(Default::default()),
            3 => services.tes = Some(Default::default()),
            4 => services.trs = Some(Default::default()),
            5 => services.htsget = Some(Default::default()),
            _ => {}
        }
    }

    if !ls_login && services.beacon.is_some() {
        let ok = Confirm::with_theme(theme)
            .with_prompt("Beacon without LS Login is OK for public tiers only — continue?")
            .default(true)
            .interact()?;
        if !ok {
            anyhow::bail!("aborted");
        }
    }

    let cfg = LabKitConfig {
        schema_version: 1,
        lab: LabSection {
            name,
            contact: if contact.is_empty() {
                None
            } else {
                Some(contact)
            },
            environment,
        },
        auth: auth_section,
        services,
        external: Default::default(),
        ferrum: Default::default(),
        meta: None,
        backend: None,
        africa: None,
        network: None,
        resources: None,
        conformance: None,
        ga4gh_infra: None,
        solum: None,
        bra: None,
    };
    write_config(output, &cfg)?;
    Ok(())
}

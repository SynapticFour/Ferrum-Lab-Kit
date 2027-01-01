# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

- **Database, files and node key survive the container.** `lab-kit.toml` names folders of the host (`~/.ferrum`), and the generated `docker-compose.yml` passed those names on although the container does not see them. Ferrum then kept everything in a folder inside the container, and `make down`, an update or a new container removed it. Every profile was affected, the Raspberry Pi kit and the Helm chart too. Now the data folder is mounted at `/data` (`FERRUM_DATA_DIR`), an object folder of your own keeps its path, and the chart claims a volume (`gateway.data`). A test asks this of every profile, and CI takes the container and the pod away and reads the file again. `make up` recognises an old `docker-compose.yml` and says how to save what is in the container.
- With S3 the node key lies in the data folder (`ferrum/keys`) and no longer in the volume `ferrum-crypt4gh-keys`. If you have that volume, copy the key first: `docker run --rm -v <project>_ferrum-crypt4gh-keys:/k -v ~/.ferrum:/d alpine sh -c 'mkdir -p /d/ferrum && cp -a /k /d/ferrum/keys'`, then give it to the owner of the folder.
- `make up-with-infra`: the services read their signing keys again (the files were closed to the accounts inside the containers). `make up-with-solum`: the sidecar starts; it refuses plain HTTP unless told that the network is private, and now listens on this computer only.
- **`lab-kit token`** signs a token for a node without ga4gh-infra, with a secret that the installer writes into `.env`. Without it nobody could upload a file to a plain node: Ferrum asks for a token, and nothing handed one out.
- The Raspberry Pi guide no longer names `curl … | bash`: the script needs the files of the repository.
- **Who uses `lab-kit generate compose` without `install-edge.sh`**: create the data folder first and set `FERRUM_UID` and `FERRUM_GID` in `.env` (`id -u`, `id -g`).

- **`make up` works again on a machine that never ran it.** `install-edge.sh` read the path of `lab-kit` together with its own progress lines and stopped with "Error 127". On macOS `scripts/stack-up.sh` also stopped at an empty option list. On Linux, and so on every Raspberry Pi, the gateway then stopped with "Permission denied", because the container did not own `~/.ferrum`; it now runs as the person who installs (`FERRUM_UID`, `FERRUM_GID` in `.env`). `make up-with-solum` stopped without `SOLUM_SIDECAR_TOKEN`; the installer now writes a token of its own. CI now runs the start from the README: start, upload a file, stop, start again, read it, remove.

- **Pin Ferrum v0.5.7** (`9fde0000`): crate and images. v0.5.7 adds the residency proof per object and in-node compute reads (R1).

- **Pin Ferrum v0.5.6** (`6d32cd11`): crate and images (`:v0.5.6`, `-edge`, `-edge-infra`, `-drs`, `-compute`, the single-standard `-trs`, `-beacon`, `-htsget`, `-wes`, `-tes`). v0.5.6 brings edge-to-hub sync end to end (F5) and federated sample filters (F1).

- **Helm: Postgres for WES, TES and TRS.** Chart 0.3.0. `generate helm` turns `database.postgres` on when the gateway serves WES, TES or TRS (same rule as Compose's `ferrum-db`); the chart then runs a Postgres StatefulSet with a persistent volume and a kept, generated password Secret, waits for it before the gateway starts and sets `FERRUM_DATABASE__URL`. `database.urlSecret` points at an existing Postgres instead. Rendering WES, TES or TRS with no database fails, as the gateway would answer 503. `values.yaml` now lists `gateway.enable.beacon` and `trs`.

- **`lab-kit status` exits non-zero when a check fails**, so it works as a post-start check in scripts. Checked against a TRS-only gateway (ADR-044): `trs` and `trs api` yes on Postgres; on SQLite `trs api` answers 503 and the command fails.

- **Ferrum v0.5.5.** Ferrum crate and image pin is tag **v0.5.5** (`5f510ae6`); images `v0.5.5`, `-edge`, `-edge-infra`, `-drs`, `-compute`. `config/ci/ferrum-image-standards.txt` names `v0.5.5`, so `--services` with a single API now picks its own image (`-trs`, `-beacon`, `-htsget`, `-wes`, `-tes`; Ferrum ADR-044). v0.5.5 adds pathogen sample metadata (F1) and a shared migration; a database it migrated cannot be opened by v0.5.4.

- **Only the APIs you need (Ferrum ADR-044).** `lab-kit generate compose --services trs` (or `drs,htsget`, ...) deploys exactly those GA4GH APIs. Lab Kit picks the smallest published Ferrum image for them: the new variants `drs` and `compute` now, and one image per standard (`trs`, `beacon`, `htsget`, `wes`, `tes`) as soon as `config/ci/ferrum-image-standards.txt` names a Ferrum release that has them (v0.5.5). Selections that used to get the full image now get a smaller one: DRS alone → `-drs`, DRS with WES/TES/TRS → `-compute`. `lab-kit build image --variant` accepts every variant.
- **Postgres for WES, TES and TRS.** These APIs keep their state in Postgres only and answered 503 in a generated Compose on SQLite. When one of them is selected, Compose now gets a `ferrum-db` service (Postgres 16, named volume) and the gateway's `FERRUM_DATABASE__URL` points at it; set `FERRUM_DB_PASSWORD` in `.env`.
- **`lab-kit status` checks every selected API.** Besides the gateway's `/health` it now asks each deployed API for its service-info (`/ga4gh/<api>/.../service-info`, Beacon `/info`), so an API that started but cannot work shows as `no`.

- **Ferrum v0.5.4.** Ferrum crate and image pin is tag **v0.5.4** (`7b3ff918`); images `v0.5.4`, `v0.5.4-edge`, `v0.5.4-edge-infra`. v0.5.4 completes ADR-043 phase 3 (slim `ferrum-core` with hooks, migrations per crate). `ferrum-core` keeps `FerrumError`, `SsrfPolicy` and the auth types Lab Kit uses; no route or behaviour change.

- **Ferrum v0.5.1 and HelixTest v0.2.2.** Ferrum crate and image pin is tag **v0.5.1** (`d82e0da6`); images `v0.5.1`, `v0.5.1-edge`, `v0.5.1-edge-infra`. v0.5.1 fixes Ferrum's built-in RS256/ES256 Passport check, which since v0.3.26 refused every signed-in request on a gateway with its own `issuer`/JWKS (Lab Kit with Keycloak and built-in auth). The DRS object list now honours access rules, and `PUT`/`DELETE` need read access.

- **Ferrum v0.5.0 and Solum v0.1.4.** Ferrum crate and image pin is tag **v0.5.0** (`32515ba6`); images `v0.5.0`, `v0.5.0-edge`, `v0.5.0-edge-infra`. v0.5.0 removes the deprecated `/ga4gh/...` aliases of Ferrum-only endpoints (ADR-042, G7); Lab Kit calls only GA4GH specification paths, so nothing changes here. Solum sidecar and companion tag **v0.1.4**.

- **Suite 2026.12 pins, updated 16 December 2026.** Ferrum crate and image pin is tag **v0.4.1** (`dfadea35`); published images `v0.4.1`, `v0.4.1-edge`, `v0.4.1-edge-infra`. ga4gh-infra Compose images default to **`:0.2.16`**. BRA companion tag **v0.2.17**, HelixTest CI revision v0.2.1 (`a40d150`). Solum stays v0.1.3. Lab Kit calls only GA4GH specification paths, so Ferrum's ADR-042 move of the Ferrum-only endpoints to `/api/v1` needs no change here.

## [0.3.0-alpha] - 2026-12-13

Tag `v0.3.0-alpha`, cut for suite 2026.12. Pins Ferrum v0.3.25 (crate and images), ga4gh-infra images 0.2.15, Solum v0.1.3, BRA v0.2.14 and HelixTest v0.1.8. Everything below since 0.2.0-alpha is in this cut.

- **Suite 2026.12 pins.** Ferrum crate and image pin is tag **v0.3.25** (`4b0f9cdf`); published images `v0.3.25`, `v0.3.25-edge`, `v0.3.25-edge-infra`. ga4gh-infra Compose images default to **`:0.2.15`** (were `:0.2.3`). Default Solum tag **v0.1.3** (was v0.1.0), BRA companion tag **v0.2.14** (was v0.2.1), HelixTest CI revision v0.1.8 (`90a3c8f`, was v0.1.3). `ferrum-core` 0.3.25 needs no Lab Kit code change.
- **Security: sqlx 0.9 and libsqlite3-sys 0.39.** Lab Kit's own `sqlx` moves from 0.8 to 0.9 (features `runtime-tokio` + `tls-rustls`, the 0.9 names for `runtime-tokio-rustls`), the version the pinned `ferrum-core` already uses. The duplicate sqlx 0.8 tree leaves `Cargo.lock`, and with it `rsa` 0.9.10 (Dependabot #19; it was only listed through `sqlx-mysql`, never compiled) and the failing Dependabot update job. `libsqlite3-sys` 0.30.1 → 0.39.0 closes RUSTSEC-2026-0459; its `deny.toml` ignore is removed. Also updated within semver: quinn-udp 0.5.16 (RUSTSEC-2026-0538), rustix 1.1.6, event-listener 5.4.2, lru 0.16.4 (unsound), and the yanked chacha20, ecdsa and pin-project-lite.

- **S3 storage with Ferrum v0.3.23's default encryption.** Ferrum v0.3.23 encrypts uploads with Crypt4GH by default and does not start with S3 storage and no key directory (Ferrum ADR-041), so an S3 profile (e.g. `drs-wes`) generated with the v0.3.23 pin would not have started. `generate compose` now mounts a named volume `ferrum-crypt4gh-keys` at `/data/ferrum/keys` and sets `FERRUM_ENCRYPTION__CRYPT4GH_KEY_DIR`; the gateway creates the key there. `generate helm` takes `[services.drs.s3] crypt4gh_key_secret` into `gateway.crypt4gh.keySecret`; the chart mounts the Secret read-only, turns key generation off, and refuses to render S3 without it. Local storage is unchanged (key next to the objects). Conformance workflow gains a `helm-template` job for these three cases.
- Ferrum crate and image pin is tag **v0.3.23** (`5b0156d3`), Apache-2.0. Published tags are `v0.3.23`, `v0.3.23-edge`, and `v0.3.23-edge-infra`. The previous pin v0.3.22 is not retagged.
- **aws-smithy-json 0.62.7** — cargo-deny RUSTSEC-2026-0661. `aws-config` 1.8.18 selects the patched decoder. 0.62.5 does not resolve beside that release.
- **serde_json 1.0.157** — cargo-deny RUSTSEC-2026-0649, RUSTSEC-2026-0650, and RUSTSEC-2026-0659. The lock no longer has 1.0.154.
- Licence is Apache-2.0 from this commit. Versions released before this change were published under the Business Source License 1.1. See [LICENSING-HISTORY.md](LICENSING-HISTORY.md). The Ferrum crate pin is v0.3.23 (`5b0156d3`), Apache-2.0. The previous pin v0.3.2 was BUSL-1.1.
- **Field board** — Pi kit, `install-on-pi.sh`, and `field-edge` memory cap speak one hardware line: Raspberry Pi 5, 8 GB (16 GB accepted), 64-bit, USB SSD or NVMe. The installer refuses other boards, 32-bit OS, `MemTotal` under 7000 MB, and a data directory on `mmcblk`. Ferrum stays at 3072 MB so Solum Track A and ga4gh-infra fit on that board. No installer profile for Mk1C, Illumina, or rack servers.
- Legacy per-service Compose fragments and Helm `services.*` images stay unpublished placeholder names. `:latest` there is not a pin; there is no public `synapticfour/ferrum-wes` (etc.) tag to invent. Default path remains `gateway.image` tag `v0.3.23`.
- **h2 0.4.16+** — cargo-deny RUSTSEC-2026-0258. The compiled graph has `h2` 0.4 only.
- **Advisory majors.** `jsonwebtoken` 12 and `rsa` 0.10. AWS clients use `default-https-client` (`rustls` 0.23). Reports write PDF with the standard fonts, without `printpdf` or `lopdf`. `rustls` 0.21, `rustls-webpki` 0.101, `h2` 0.3, and `crypto-bigint` 0.5 are gone from the compiled graph. `Cargo.lock` still records `rsa` 0.9.10 because `sqlx` 0.8 lists its unused MySQL driver, and `sqlx` 0.9 lists `rsa` 0.10.0-rc.18 there. Neither driver is compiled. `cargo deny check advisories` does not see them. No published `sqlx` uses `rsa` >= 0.10.0 for that driver.
- HelixTest CI pin **v0.1.3** (`1832c04`). Ferrum image pin **v0.3.23** (`5b0156d3`).
- The software is free under Apache-2.0. Paid are services and commitments. Lab Kit is not a separate copyright licence. Prices are on the consulting page. [Ferrum COMMERCIAL.md](https://github.com/SynapticFour/Ferrum/blob/main/docs/COMMERCIAL.md).
- **`federated-node` profile** — Beacon v2 boolean+count, DRS, Passport-on-DRS (ga4gh-infra), service-registry auto-register, Traefik TLS on **8443**. TES/WES off unless you opt in. Compose-up is **not** an EGA/GDI/ELIXIR membership card. [docs/FEDERATED-NODE.md](docs/FEDERATED-NODE.md).
- **`archive-submitter` profile** — Ferrum-edge + Metadata Store, no WES/TES. Writes reviewable GHGA/EGA/H3Africa bundles + DRS IDs via Ferrum `ferrum meta export`. Does **not** upload to EGA. Not a fifth SKU. `lab-kit init --profile archive-submitter --non-interactive`.
- **BRA workbench companion** — `[bra]` config, `bra.yml`, CLI `--with-bra`, profile `bra-companion`. Lab Kit does not ship a BRA image (`BRA_IMAGE` required). Not a combo SKU. [docs/BRA-CO-DEPLOY.md](docs/BRA-CO-DEPLOY.md).
- **SPDX on first-party `.rs`** — `// SPDX-License-Identifier: Apache-2.0`; CI `spdx.yml`.
- Pin Ferrum **v0.3.23** (`5b0156d3`) for `ferrum-core` and the published GHCR tags `v0.3.23`, `v0.3.23-edge`, `v0.3.23-edge-infra`.
- Toolchain is rustc **1.100**. `ferrum-core` 0.3.23 declares that rust-version. rustc 1.91.1 cannot compile the pin.
- Solum sidecar pin **v0.1.0** (same tag as Solum-Demo). Historical companion SHA `6b4519c` is retired.
- ga4gh-infra Compose image tags **0.2.3** (`ga4gh-infra-v0.2.3` stack publish).

## [0.2.0-alpha] - 2026-08-15

Named Ferrum image variants so a Beacon/DRS stack can pull a smaller gateway binary. Ferrum pin: `a4ba89911e207b9597e03c321f0e18ea9112d57a`.

### Added

- **Ferrum image variants** — generated Compose/Helm pin `:<sha>-edge` (Beacon/DRS) or `:<sha>-edge-infra` (ga4gh-infra co-deploy) instead of always the full monolith. `lab-kit build image --variant edge --platform linux/arm64` builds from the pinned Ferrum SHA.

## [0.1.0-alpha] - 2026-08-15

First tagged on-ramp: generate Compose/Helm/systemd for a **selected** Ferrum GA4GH subset (one monolith image, `FERRUM_SERVICES__ENABLE_*`). Ferrum pin: `6788bfe11860b5fe49bae72d120373f78a0b023f` (`ghcr.io/synapticfour/ferrum:<sha>`, published by Ferrum’s GHCR workflow on that commit).

### Added

- **`lab-kit adapters check`** — probes POSIX/SQLite locally and reports SLURM/S3/Nextflow configuration without submitting jobs. Ferrum still owns runtime GA4GH I/O.
- **`lab-kit generate infra-secrets`** — local RSA PEMs + `secrets.env` for ga4gh-infra (gitignored). Wired into `install-edge.sh --with-infra`, `scripts/stack-up.sh`, and the Raspberry Pi kit.
- **SHA image pins** — `config/ci/ferrum-image.txt` / `ferrum-image-arm64.txt`; generated Compose/Helm/Pi kit/install-edge default to `ghcr.io/synapticfour/ferrum:<git-sha>`. `./scripts/bump-ferrum.sh` updates the pin files.
- **Signed PDF license tokens** — `flk1.<payload>.<sig>` (Ed25519). Unsigned `flk_` blobs are rejected. No issuing private key in the repository.
- **CI** — `cargo deny check` (`deny.toml`), CodeQL SARIF upload, blocking dependency-review on PRs. Dependabot stays off (same as before the due-diligence pass).
- Engineering ADRs in [DECISIONS.md](DECISIONS.md) (monolith on-ramp, auth ownership, signed licenses).
- **Monolith runtime path** — `docker-compose.gateway.yml` pulls `ghcr.io/synapticfour/ferrum` and injects `FERRUM_SERVICES__ENABLE_*` from the selected profile (usable `docker compose up`).
- **Solum companion** — `[solum]` config, `solum.yml` + `Dockerfile.solum-sidecar`, CLI `--with-solum`, profiles `field-edge+solum` / `field-edge+infra+solum`, `make up-with-solum` / `up-with-infra-solum`, [docs/SOLUM-CO-DEPLOY.md](docs/SOLUM-CO-DEPLOY.md).
- **Raspberry Pi field kit** — `lab-kit generate raspberry-pi` (alias `pi`) writes a portable `pi-kit/` (compose, `.env` ARM64, `install-on-pi.sh`); `make pi-kit`; [docs/RASPBERRY-PI.md](docs/RASPBERRY-PI.md).
- **ga4gh-infra external mode** — `co-deploy-external.yml` (no local broker containers); broker port applied to co-deploy compose.
- **`.env.example`** — Ferrum / ga4gh-infra / Solum variables for compose and CLI.
- Helm `deployment-gateway.yaml` / `deployment-solum.yaml`; systemd emits `ferrum-gateway.service` (+ optional Solum).

### Changed

- README (EN/DE) and operator docs describe Lab Kit as a **Compose/Helm/systemd on-ramp**, not a BYO-SLURM/S3/OIDC runtime inside Ferrum.
- Official MariaDB **BUSL-1.1** license text. BUSL is not described as OSI open source.
- `lab-kit conformance run` always invokes HelixTest with `--all --mode ferrum` and kills the process on timeout.
- systemd units write `gateway.env`; Ferrum does not read `lab-kit.toml`.
- Helm `values.yaml` gateway image uses the SHA pin. Legacy per-service `:latest` images remain unpublished placeholders (`--legacy-per-service`). Solum `lab-kit` tag is a local compose-build name, not GHCR.
- Default compose/Helm/systemd no longer depend on unpublished per-service images; `--legacy-per-service` retains the old fragments.
- Health checks and edge installer wait on gateway port **8080**.
- Ferrum `ferrum-core` and container image pins moved to `6788bfe11860b5fe49bae72d120373f78a0b023f`. `./scripts/bump-ferrum.sh` also rewrites operator defaults (`.env.example`, gateway compose, Helm values, `install-edge` fallback).

### Security

- ga4gh-infra compose requires env secrets (`${VAR:?…}`); no committed `dev-*` defaults.
- Generated Compose emits `${FERRUM_S3_ACCESS_KEY_ID}` / `${FERRUM_S3_SECRET_ACCESS_KEY}` instead of copying keys from TOML.
- Visa JWKS fetch is fail-closed (issuer allowlist + 10-minute TTL). Controlled access without a grant is **Denied**.
- `auth.provider = "ldap"` is rejected at config validate.
- Ingest HTTP client uses a 30-second timeout.

### Fixed

- Empty or skip-only HelixTest JSON is not a conformance pass. Unparseable license expiry is fail-closed.
- Field-edge profile environment is `field`; `auth.mode` is accepted as an alias for `auth.provider`.
- Edge / co-deploy overlays now apply to a real `ferrum-gateway` service (previously orphaned patches).

[0.2.0-alpha]: https://github.com/SynapticFour/Ferrum-Lab-Kit/releases/tag/v0.2.0-alpha
[0.1.0-alpha]: https://github.com/SynapticFour/Ferrum-Lab-Kit/releases/tag/v0.1.0-alpha

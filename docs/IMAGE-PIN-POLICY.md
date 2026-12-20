# Image pin policy

**Status:** 2026-08-15
**Repo:** Ferrum-Lab-Kit

## Policy

| Context | Rule |
|---------|------|
| **Generated Compose / Helm / Pi kit / install-edge** | Use the **variant** SHA tag: `full` → `config/ci/ferrum-image.txt` (`:<sha>`), `edge` → `ferrum-image-edge.txt` (`:<sha>-edge`), `edge-infra` → `ferrum-image-edge-infra.txt`. ARM64 Pi kits use `ferrum-image-arm64.txt` (edge). `drs` and `compute` use `ferrum-image-drs.txt` and `ferrum-image-compute.txt`. The single-standard images (`trs`, `beacon`, `htsget`, `wes`, `tes`; Ferrum ADR-044, from v0.5.5) are `<base>-<name>`, with `<base>` from `ferrum-image-standards.txt`; while that file has no image line, Lab Kit uses `edge` or `compute` for them. `FerrumImageVariant::select` picks the smallest of these for the selected APIs. Do **not** emit floating `:latest`. |
| **Pilot / production** | Prefer digest pins (`image@sha256:…`) or SemVer tags when Ferrum publishes them. Override with `FERRUM_IMAGE`. |
| **Third-party infra** (Traefik, Postgres, …) | Pin minor/major versions (e.g. `traefik:v3.3`); bump deliberately in a PR with notes. |
| **ga4gh-infra siblings** | Use version env vars (`MOCK_IDP_VERSION`, etc.) already present in compose; keep defaults aligned with published infra tags. |
| **Legacy per-service fragments** | `--legacy-per-service` still names unpublished `synapticfour/ferrum-*` images. The `:latest` suffix there is **not** a pin and there is no GHCR tag to invent. Operators who use that path must build and tag their own images. Default generate (no flag) uses the SHA above. |
| **Solum sidecar** | Compose default `synapticfour/solum-sidecar:lab-kit` is a **local build tag** (see `Dockerfile.solum-sidecar`), not a published GHCR image. Set `SOLUM_IMAGE` or Helm `solum.image` to a real registry tag for pilots. |
| **Custom arch / air-gap** | `lab-kit build image --variant edge --platform linux/arm64` clones the pinned Ferrum SHA and runs Ferrum’s `deploy/Dockerfile`. |

`./scripts/bump-ferrum.sh` rewrites the git pin **and** the full / edge / edge-infra / arm64 / drs / compute / standards image pin files.

## Review

Include this file in the monthly hygiene pass ([MONTHLY-DEPENDENCY-HYGIENE](https://github.com/SynapticFour/synapticfour-infra/blob/main/docs/MONTHLY-DEPENDENCY-HYGIENE.md)).

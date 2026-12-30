// SPDX-License-Identifier: Apache-2.0
//! Default Ferrum container image pins (must not float `:latest` for generated artefacts).
//!
//! Named variants match Ferrum GHCR tags (Ferrum `docs/IMAGE-VARIANTS.md`): the bundles
//! `full`, `edge`, `edge-infra`, `drs` and `compute`, and since Ferrum v0.5.5 one image
//! per GA4GH standard (`trs`, `beacon`, `htsget`, `wes`, `tes`; Ferrum ADR-044).
//! [`FerrumImageVariant::from_config`] picks the smallest published image that serves
//! every selected API.

use std::collections::BTreeSet;

use lab_kit_core::{is_co_deploy, LabKitConfig, ServiceId, ServiceRegistry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FerrumImageVariant {
    /// Default `ferrum-gateway` features (every standard, Passports, discovery).
    Full,
    /// `--features edge` — DRS + Beacon + htsget.
    Edge,
    /// `edge` + `external-auth` (ga4gh-infra clearinghouse + discovery).
    EdgeInfra,
    /// DRS alone (profile-drs).
    Drs,
    /// DRS + WES + TES + TRS (profile-compute, with Nextflow).
    Compute,
    /// TRS alone (ADR-044, Postgres).
    Trs,
    /// Beacon v2 alone, no DRS (ADR-044); variants come from `ferrum beacon-index`.
    Beacon,
    /// htsget with DRS as its object store (ADR-044).
    Htsget,
    /// WES alone with Nextflow (ADR-044, Postgres).
    Wes,
    /// TES alone (ADR-044, Postgres).
    Tes,
}

/// The GA4GH APIs Lab Kit can deploy in the gateway.
const STANDARDS: [ServiceId; 6] = [
    ServiceId::Drs,
    ServiceId::Htsget,
    ServiceId::Wes,
    ServiceId::Tes,
    ServiceId::Beacon,
    ServiceId::Trs,
];

impl FerrumImageVariant {
    pub const ALL: [Self; 10] = [
        Self::Full,
        Self::Edge,
        Self::EdgeInfra,
        Self::Drs,
        Self::Compute,
        Self::Trs,
        Self::Beacon,
        Self::Htsget,
        Self::Wes,
        Self::Tes,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Edge => "edge",
            Self::EdgeInfra => "edge-infra",
            Self::Drs => "drs",
            Self::Compute => "compute",
            Self::Trs => "trs",
            Self::Beacon => "beacon",
            Self::Htsget => "htsget",
            Self::Wes => "wes",
            Self::Tes => "tes",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        Self::ALL.into_iter().find(|v| v.as_str() == raw)
    }

    /// One image per GA4GH standard (ADR-044), published from Ferrum v0.5.5.
    pub fn is_single_standard(self) -> bool {
        matches!(
            self,
            Self::Trs | Self::Beacon | Self::Htsget | Self::Wes | Self::Tes
        )
    }

    /// WES, TES and TRS keep their state in Postgres only; on SQLite they answer 503.
    /// Lab Kit adds a Postgres service for these (see `compose.rs`).
    pub fn serves_postgres_only_apis(self, services: &BTreeSet<ServiceId>) -> bool {
        services
            .iter()
            .any(|s| matches!(s, ServiceId::Wes | ServiceId::Tes | ServiceId::Trs))
            && !matches!(
                self,
                Self::Edge | Self::EdgeInfra | Self::Beacon | Self::Drs
            )
    }

    /// Choose a published variant from the selected surfaces (not a custom compile).
    pub fn from_config(cfg: &LabKitConfig) -> Self {
        Self::select(
            &deployed_standards(cfg),
            is_co_deploy(cfg),
            standard_images_published(),
        )
    }

    /// The smallest image that serves every API in `services`.
    ///
    /// - ga4gh-infra co-deploy needs `external-auth`: `edge-infra` for DRS/Beacon/htsget,
    ///   otherwise `full`.
    /// - One standard alone → its own image (when published), DRS alone → `drs`,
    ///   DRS + htsget → `htsget`.
    /// - Within {DRS, Beacon, htsget} → `edge`; within {DRS, WES, TES, TRS} → `compute`.
    /// - Anything else → `full`.
    pub fn select(
        services: &BTreeSet<ServiceId>,
        co_deploy: bool,
        single_standard_published: bool,
    ) -> Self {
        let within = |set: &[ServiceId]| services.iter().all(|s| set.contains(s));
        let edge_set = [ServiceId::Drs, ServiceId::Beacon, ServiceId::Htsget];
        let compute_set = [
            ServiceId::Drs,
            ServiceId::Wes,
            ServiceId::Tes,
            ServiceId::Trs,
        ];
        if co_deploy {
            return if within(&edge_set) {
                Self::EdgeInfra
            } else {
                Self::Full
            };
        }
        if services.is_empty() {
            return Self::Edge;
        }
        let only = |s: ServiceId| services.len() == 1 && services.contains(&s);
        if single_standard_published {
            for (s, v) in [
                (ServiceId::Trs, Self::Trs),
                (ServiceId::Wes, Self::Wes),
                (ServiceId::Tes, Self::Tes),
                (ServiceId::Beacon, Self::Beacon),
                (ServiceId::Htsget, Self::Htsget),
            ] {
                if only(s) {
                    return v;
                }
            }
            if within(&[ServiceId::Drs, ServiceId::Htsget]) && services.contains(&ServiceId::Htsget)
            {
                return Self::Htsget;
            }
        }
        if only(ServiceId::Drs) {
            return Self::Drs;
        }
        if within(&edge_set) {
            return Self::Edge;
        }
        if within(&compute_set) {
            return Self::Compute;
        }
        Self::Full
    }
}

/// The GA4GH APIs this config deploys in the gateway (external ones excluded).
pub fn deployed_standards(cfg: &LabKitConfig) -> BTreeSet<ServiceId> {
    let registry = ServiceRegistry::from_config(cfg);
    STANDARDS
        .into_iter()
        .filter(|s| registry.is_deployed(*s))
        .collect()
}

fn pin(raw: &'static str) -> &'static str {
    // Each pin file is read once; leaking the parsed line keeps the `&'static str` API.
    Box::leak(first_pin(raw).into_boxed_str())
}

pub fn default_ferrum_image() -> &'static str {
    static PIN: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    PIN.get_or_init(|| pin(include_str!("../../../config/ci/ferrum-image.txt")))
}

pub fn default_ferrum_image_arm64() -> &'static str {
    static PIN: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    PIN.get_or_init(|| pin(include_str!("../../../config/ci/ferrum-image-arm64.txt")))
}

pub fn default_ferrum_image_edge() -> &'static str {
    static PIN: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    PIN.get_or_init(|| pin(include_str!("../../../config/ci/ferrum-image-edge.txt")))
}

pub fn default_ferrum_image_edge_infra() -> &'static str {
    static PIN: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    PIN.get_or_init(|| {
        pin(include_str!(
            "../../../config/ci/ferrum-image-edge-infra.txt"
        ))
    })
}

pub fn default_ferrum_image_drs() -> &'static str {
    static PIN: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    PIN.get_or_init(|| pin(include_str!("../../../config/ci/ferrum-image-drs.txt")))
}

pub fn default_ferrum_image_compute() -> &'static str {
    static PIN: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    PIN.get_or_init(|| pin(include_str!("../../../config/ci/ferrum-image-compute.txt")))
}

/// Base of the single-standard images (`<base>-trs`, ...), or `None` while the pinned
/// Ferrum release predates them (file without an image line).
pub fn standard_images_base() -> Option<&'static str> {
    static PIN: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();
    *PIN.get_or_init(|| {
        include_str!("../../../config/ci/ferrum-image-standards.txt")
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| &*Box::leak(l.to_string().into_boxed_str()))
    })
}

pub fn standard_images_published() -> bool {
    standard_images_base().is_some()
}

pub fn default_ferrum_image_for(variant: FerrumImageVariant) -> String {
    match variant {
        FerrumImageVariant::Full => default_ferrum_image().into(),
        FerrumImageVariant::Edge => default_ferrum_image_edge().into(),
        FerrumImageVariant::EdgeInfra => default_ferrum_image_edge_infra().into(),
        FerrumImageVariant::Drs => default_ferrum_image_drs().into(),
        FerrumImageVariant::Compute => default_ferrum_image_compute().into(),
        single => match standard_images_base() {
            Some(base) => format!("{base}-{}", single.as_str()),
            // Not published for the pinned release: the bundle that serves it.
            None => default_ferrum_image_for(match single {
                FerrumImageVariant::Beacon | FerrumImageVariant::Htsget => FerrumImageVariant::Edge,
                _ => FerrumImageVariant::Compute,
            }),
        },
    }
}

pub fn pinned_ferrum_revision() -> &'static str {
    static PIN: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    PIN.get_or_init(|| pin(include_str!("../../../config/ci/ferrum-revision.txt")))
}

fn first_pin(raw: &str) -> String {
    raw.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        // The file is compiled in, so this can only happen to whoever empties it. An old image
        // named here instead would reach a user without a word: it said v0.5.10 for ten releases.
        .expect("a pin file in config/ci names an image")
        .to_string()
}

#[cfg(test)]
mod tests {
    use lab_kit_core::parse_config;

    use super::*;

    #[test]
    fn field_edge_selects_edge_variant() {
        let cfg = parse_config(include_str!("../../../config/profiles/field-edge.toml")).unwrap();
        assert_eq!(
            FerrumImageVariant::from_config(&cfg),
            FerrumImageVariant::Edge
        );
        assert!(default_ferrum_image_for(FerrumImageVariant::Edge).ends_with("-edge"));
    }

    #[test]
    fn field_edge_infra_selects_edge_infra_variant() {
        let cfg = parse_config(include_str!(
            "../../../config/profiles/field-edge+infra.toml"
        ))
        .unwrap();
        assert_eq!(
            FerrumImageVariant::from_config(&cfg),
            FerrumImageVariant::EdgeInfra
        );
        assert!(default_ferrum_image_for(FerrumImageVariant::EdgeInfra).contains("-edge-infra"));
    }

    #[test]
    fn institute_selects_full_variant() {
        let cfg = parse_config(include_str!("../../../config/profiles/institute.toml")).unwrap();
        assert_eq!(
            FerrumImageVariant::from_config(&cfg),
            FerrumImageVariant::Full
        );
        let img = default_ferrum_image_for(FerrumImageVariant::Full);
        assert!(img.contains("ghcr.io/synapticfour/ferrum:"));
        assert!(!img.ends_with("-edge"));
        assert!(!img.contains("-edge-infra"));
    }

    #[test]
    fn beacon_only_selects_beacon_variant() {
        let cfg = parse_config(include_str!("../../../config/profiles/beacon-only.toml")).unwrap();
        assert_eq!(
            FerrumImageVariant::from_config(&cfg),
            FerrumImageVariant::Beacon
        );
        // Derived from the pin file the code reads, not from a version written here.
        // This asserted ":v0.5.10-beacon" and so had to be edited by hand on every Ferrum
        // bump -- it was found by failing on the move to v0.5.18, seven releases after the
        // number in it was last true. What is worth holding is the relationship: the beacon
        // variant is the standards base with "-beacon" after it.
        let base = standard_images_base().expect("the pinned release publishes standard images");
        assert_eq!(
            default_ferrum_image_for(FerrumImageVariant::Beacon),
            format!("{base}-beacon")
        );
    }

    fn set(ids: &[ServiceId]) -> BTreeSet<ServiceId> {
        ids.iter().copied().collect()
    }

    #[test]
    fn smallest_image_per_selection() {
        use FerrumImageVariant as V;
        use ServiceId::*;
        let cases: &[(&[ServiceId], bool, V)] = &[
            (&[Trs], true, V::Trs),
            (&[Wes], true, V::Wes),
            (&[Tes], true, V::Tes),
            (&[Beacon], true, V::Beacon),
            (&[Htsget], true, V::Htsget),
            (&[Drs, Htsget], true, V::Htsget),
            (&[Drs], true, V::Drs),
            (&[Drs, Beacon], true, V::Edge),
            (&[Drs, Beacon, Htsget], true, V::Edge),
            (&[Drs, Wes], true, V::Compute),
            (&[Wes, Tes, Trs], true, V::Compute),
            (&[Beacon, Wes], true, V::Full),
            (&[Drs, Htsget, Wes], true, V::Full),
            // Before Ferrum v0.5.5 there are no single-standard images.
            (&[Trs], false, V::Compute),
            (&[Beacon], false, V::Edge),
            (&[Htsget], false, V::Edge),
            (&[Drs], false, V::Drs),
        ];
        for (ids, published, want) in cases {
            assert_eq!(
                FerrumImageVariant::select(&set(ids), false, *published),
                *want,
                "{ids:?} published={published}"
            );
        }
    }

    #[test]
    fn co_deploy_needs_external_auth() {
        use ServiceId::*;
        assert_eq!(
            FerrumImageVariant::select(&set(&[Beacon]), true, true),
            FerrumImageVariant::EdgeInfra
        );
        assert_eq!(
            FerrumImageVariant::select(&set(&[Trs]), true, true),
            FerrumImageVariant::Full
        );
    }

    #[test]
    fn every_variant_parses_and_has_an_image() {
        for v in FerrumImageVariant::ALL {
            assert_eq!(FerrumImageVariant::parse(v.as_str()), Some(v));
            let img = default_ferrum_image_for(v);
            assert!(img.starts_with("ghcr.io/synapticfour/ferrum:"), "{img}");
            assert!(!img.ends_with(":latest"), "{img}");
        }
        assert!(default_ferrum_image_for(FerrumImageVariant::Drs).ends_with("-drs"));
        assert!(default_ferrum_image_for(FerrumImageVariant::Compute).ends_with("-compute"));
    }

    #[test]
    fn postgres_only_apis() {
        use ServiceId::*;
        assert!(FerrumImageVariant::Trs.serves_postgres_only_apis(&set(&[Trs])));
        assert!(FerrumImageVariant::Compute.serves_postgres_only_apis(&set(&[Drs, Wes])));
        assert!(FerrumImageVariant::Full.serves_postgres_only_apis(&set(&[Beacon, Tes])));
        assert!(!FerrumImageVariant::Edge.serves_postgres_only_apis(&set(&[Drs, Beacon])));
        assert!(!FerrumImageVariant::Drs.serves_postgres_only_apis(&set(&[Drs])));
    }
}

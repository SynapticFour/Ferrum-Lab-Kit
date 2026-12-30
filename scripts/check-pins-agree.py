#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Every place in this repository that names a suite version has to name the same one.

A version stands in up to sixteen places here. A repin that catches fifteen of them leaves
everything green, because nothing compared the sixteenth with the rest: that is how the default
Solum tag in lab-kit-core stayed at v0.1.7 while the profiles said v0.1.8, and how the Helm
values kept Ferrum v0.5.10 for ten releases.

For each product one file is the source, and every other mention has to match it. A pattern that
finds nothing is an error too: then the file moved, and the check would pass without looking.

  python3 scripts/check-pins-agree.py
"""
from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
V = r"(v\d+\.\d+\.\d+)"
SHA = r"([0-9a-f]{40})"

# name: (source file, pattern in it, [(files, pattern)])
PINS = {
    "Ferrum revision": ("config/ci/ferrum-revision.txt", rf"^{SHA}$", [
        ("config/ci/ferrum-image*.txt", rf"^ghcr\.io/synapticfour/ferrum:{SHA}"),
        ("crates/lab-kit-ferrum/Cargo.toml", rf'Ferrum\.git", rev = "{SHA}"'),
        ("Cargo.lock", rf"Ferrum\.git\?rev={SHA}#"),
        ("README.md", rf"is Ferrum tag \*\*v[\d.]+\*\* \(`{SHA}`"),
        ("README.de.md", rf"ist Ferrum-Tag \*\*v[\d.]+\*\* \(`{SHA}`"),
        ("docs/FOR-EVALUATORS.md", rf"pins Ferrum tag \*\*v[\d.]+\*\* at `{SHA}`"),
    ]),
    "Ferrum tag": ("config/ci/ferrum-revision.txt", rf"^# Current pin: Ferrum tag {V}", [
        ("deploy/helm/values.yaml", rf"synapticfour/ferrum:{V}"),
        ("deploy/docker-compose/docker-compose.*.yml", rf"synapticfour/ferrum:{V}"),
        ("install-edge.sh", rf"synapticfour/ferrum:{V}-edge"),
        (".github/workflows/bump-ferrum-schedule.yml", rf"FERRUM_SUITE_TAG: {V}"),
        ("README.md", rf"is Ferrum tag \*\*{V}\*\*"),
        ("README.de.md", rf"ist Ferrum-Tag \*\*{V}\*\*"),
        ("docs/IDENTITY.md", rf"Ferrum git pin: \*\*{V}\*\*"),
        ("docs/FOR-EVALUATORS.md", rf"pins Ferrum tag \*\*{V}\*\*"),
        ("docs/README.md", rf"the {V} pin"),
        ("docs/BUSINESS-MODEL.md", rf"pinned Ferrum version is {V}"),
    ]),
    "Solum tag": ("crates/lab-kit-core/src/config.rs", rf'fn default_solum_tag\(\) -> String \{{[^}}]*?"{V}"', [
        (".env.example", rf"^SOLUM_REF={V}"),
        ("config/lab-kit.example.toml", rf'solum_tag = "{V}"'),
        ("config/profiles/*solum*.toml", rf'^solum_tag = "{V}"'),
        ("deploy/docker-compose/solum.yml", rf"SOLUM_REF:-{V}"),
        ("deploy/docker-compose/Dockerfile.solum-sidecar", rf"^ARG SOLUM_REF={V}"),
        ("docs/SOLUM-CO-DEPLOY.md", rf'solum_tag = "{V}"'),
    ]),
    "BRA tag": ("crates/lab-kit-core/src/config.rs", rf'fn default_bra_tag\(\) -> String \{{[^}}]*?"{V}"', [
        (".env.example", rf"BRA_IMAGE=bioresearch-assistant:{V}"),
        ("config/profiles/bra-companion.toml", rf'^bra_tag = "{V}"'),
        ("deploy/docker-compose/bra.yml", rf"tag {V} or later"),
        ("docs/BRA-CO-DEPLOY.md", rf'(?:Pin BRA \*\*|bra_tag = "){V}'),
    ]),
    "ga4gh-infra images": (".env.example", r"^AAI_BROKER_VERSION=(\d+\.\d+\.\d+)$", [
        (".env.example", r"^\w+_VERSION=(0\.\d+\.\d+)$"),
        ("deploy/docker-compose/infra.yml", r"_VERSION:-(\d+\.\d+\.\d+)\}"),
    ]),
    "HelixTest revision": ("config/ci/helixtest-revision.txt", r"^([0-9a-f]{12})[0-9a-f]{28}$", [
        ("docs/IDENTITY.md", r"HelixTest pin for CI: tag \*\*v[\d.]+\*\* / SHA \*\*`([0-9a-f]{12})`"),
        ("docs/CONFORMANCE.md", r"currently \*\*`([0-9a-f]{12})`"),
    ]),
}


def check(root: Path) -> tuple[list[str], int, int]:
    wrong: list[str] = []
    compared, places = 0, set()
    for name, (source, pattern, others) in PINS.items():
        found = re.findall(pattern, (root / source).read_text(encoding="utf-8"), re.M)
        if len(found) != 1:
            wrong.append(f"{name}: {source} names it {len(found)} times, expected once")
            continue
        for glob, other in others:
            files = sorted(p for p in root.glob(glob) if p.is_file())
            hits = 0
            for path in files:
                text = path.read_text(encoding="utf-8")
                for m in re.finditer(other, text, re.M):
                    hits += 1
                    places.add((path, name))
                    if m[1] != found[0]:
                        line = text.count("\n", 0, m.start(1)) + 1
                        wrong.append(f"{name}: {path.relative_to(root)}:{line} says {m[1]}, {source} says {found[0]}")
            compared += hits
            if not hits:
                wrong.append(f"{name}: nothing found in {glob}; has the file or the wording changed?")
    return wrong, compared, len(places)


def main() -> int:
    wrong, compared, places = check(ROOT)
    for line in wrong:
        print(f"check-pins-agree: WRONG {line}", file=sys.stderr)
    if wrong:
        return 1
    print(f"check-pins-agree: ok {len(PINS)} pins, {compared} mentions in {places} places say the same")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

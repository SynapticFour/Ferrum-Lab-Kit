# Getting started

Ferrum Lab Kit wraps the **Ferrum monolith image**. It does not implement DRS/WES/TES itself.

## Compose (shortest)

```bash
git clone https://github.com/SynapticFour/Ferrum-Lab-Kit.git && cd Ferrum-Lab-Kit
make up
```

Equivalent: `./install-edge.sh`. Gateway: `http://127.0.0.1:8080/health`.

Optional companions:

```bash
make up-with-infra
make up-with-solum
make up-with-infra-solum
```

Stop: `make down`. The data stays in `~/.ferrum` (`FERRUM_DATA_DIR`), also after `make destroy`, which removes the containers and the volumes of the companions.

## Write and read protected data

Everybody who reaches the node may ask the Beacon and read `/health`. Uploads and protected files need a token. With ga4gh-infra people sign in there. Without it, the secret in `.env` signs one:

```bash
export FERRUM_GATEWAY_URL=http://127.0.0.1:8080
export FERRUM_TOKEN="$(lab-kit token --name ada)"
lab-kit ingest upload --file reads.fastq.gz
```

The file belongs to the name. `--role analyst` reads and analyses, `--role admin` may do everything. A token is valid for 12 hours, 24 at most.

## CLI (optional)

Needs [Rust](https://rustup.rs):

```bash
./install.sh              # release build → target/release/lab-kit
./install.sh --install    # cargo install (default: ~/.cargo/bin)
```

Then, for a Beacon v2 + DRS edge:

```bash
cp .env.example .env
mkdir -p ~/.ferrum/objects
printf 'FERRUM_UID=%s\nFERRUM_GID=%s\nFERRUM_JWT_SECRET=%s\n' "$(id -u)" "$(id -g)" "$(openssl rand -hex 32)" >> .env
lab-kit init --profile field-edge --non-interactive
lab-kit generate compose --config lab-kit.toml --fragments deploy/docker-compose -o docker-compose.yml
docker compose -f docker-compose.yml up -d
```

Field board: Raspberry Pi 5, 8 GB, 64-bit, USB SSD or NVMe. `make pi-kit` then on the device `cd pi-kit && ./install-on-pi.sh`. Guide: [RASPBERRY-PI.md](RASPBERRY-PI.md).

Optional BRA workbench (bring `BRA_IMAGE`; not a combo SKU): `lab-kit init --profile bra-companion --non-interactive` then `lab-kit generate compose --with-bra`. See [BRA-CO-DEPLOY.md](BRA-CO-DEPLOY.md).

Profiles set `FERRUM_SERVICES__ENABLE_*` on a named Ferrum image variant (`-edge`, `-edge-infra`, or full). Details: [FERRUM-INTEGRATION.md](FERRUM-INTEGRATION.md).

## Only the APIs you need

`--services` picks the GA4GH APIs, whatever `[services]` in `lab-kit.toml` says (settings of the listed sections are kept):

```bash
lab-kit generate compose --config lab-kit.toml --services trs -o docker-compose.yml
lab-kit generate compose --config lab-kit.toml --services drs,htsget -o docker-compose.yml
```

Lab Kit takes the smallest published Ferrum image that serves them (Ferrum ADR-044, `docs/BUILDING-BLOCKS.md` in Ferrum):

| APIs | Image |
|------|-------|
| one of TRS, WES, TES, Beacon, htsget | its own image `-trs`, `-wes`, `-tes`, `-beacon`, `-htsget` (from Ferrum v0.5.5; before that the bundle below) |
| DRS | `-drs` |
| DRS and htsget | `-htsget` (from v0.5.5), else `-edge` |
| within DRS, Beacon, htsget | `-edge` (`-edge-infra` with ga4gh-infra) |
| within DRS, WES, TES, TRS | `-compute` |
| anything else, or ga4gh-infra with WES/TES/TRS | full image |

WES, TES and TRS keep their state in Postgres only (on SQLite they answer 503). When one of them is selected, the generated Compose adds a `ferrum-db` service (Postgres 16, volume `ferrum-db`) and points the gateway at it; set `FERRUM_DB_PASSWORD` in `.env`. The generator logs the image it chose. `FERRUM_IMAGE` in `.env` still overrides it.

After `docker compose up -d`, `lab-kit status --config lab-kit.toml` checks the gateway's `/health` and the service-info of every selected API, so an API that started but cannot work (for example WES without its database) shows as `no`.

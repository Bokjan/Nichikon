# Nichikon

A read-only monitoring system for a home battery (Nichicon ESS-T6XG1): a collector in the home network reads the device over ECHONET Lite, a server stores the values in PostgreSQL, and a web app in Japanese shows the present and the history. The server is deployed, and the collector is released.

## Layout

```
crates/collector/   program in the home: finds and reads the device, delivers raw values
crates/server/      server: intake, decoding, storage, rollups, API, delivery of the pages
crates/protocol/    messages between collector and server, limits, required properties
crates/decoder/     raw properties → values, energy from counters (used by the server)
crates/echonet/     ECHONET Lite: frames, discovery, reading
crates/simulator/   simulated device for development and tests
crates/history/     years of made-up history for development
migrations/         database
web/                React app; web/build/ has the steps of its build
scripts/            development: everything together, database, .sqlx; installation of the collector (install.sh, install.ps1)
deploy/             server in production: image, compose files, deployment, backup, restore
.github/workflows/  builds and tests the collector on every system, prepares a release
tools/              Python: read-only look at the real device, table of postal codes
docs/               documents, see below
```

In the code, a `site` is a home, and a `viewer` is somebody with whom it is shared.

## Commands

```sh
scripts/dev-stack.sh              # run everything with a simulated device; --history adds five years of data
scripts/dev-db.sh start           # only PostgreSQL; prints its address

cargo fmt --all --check
cargo clippy --workspace --all-targets
NICHIKON_TEST_DATABASE_URL=<address> cargo test --workspace    # without the variable, tests with a database are skipped

pnpm --dir web install
pnpm --dir web check              # types, format, generated types
pnpm --dir web test

DATABASE_URL=<address> scripts/sqlx-prepare.sh                              # after a change of SQL or a migration
cargo run -p nichikon-server -- openapi > crates/server/openapi.json        # after a change of the API
pnpm --dir web run api                                                      # then the types of the web app
```

More about each, and release builds: [docs/development.md](docs/development.md).

## Rules

**Device**

- Never send Set to the device or write code for it. Only Get.
- Only one program at a time can use UDP 3610. Use the simulator unless the question is about the real device.

**Privacy and security**

- The repository is public. No real IP or MAC addresses, identification or serial numbers, host names or credentials, also not in tests and examples. Use `192.0.2.0/24` and `example.com`.
- Identification and serial numbers never get into logs, readings or rollups. Only the owner of a home may see the serial number.
- Every endpoint has a line in the table of `crates/server/tests/integration/permissions.rs`, also those without a login. Those for a home take one of the arguments that check permission (`crates/server/src/api/mod.rs`). A home that a user may not see is a 404.
- Passwords, tokens and cookies never get into logs, errors or addresses.

**Data**

- A missing value is `null` or 「－」, never 0, and an old value never looks like a present one.
- Energy comes from differences of counters, never from adding up power.
- Collectors in homes are older than the server: messages have to stay compatible in both directions.
- Never change a file in `migrations/` that has been deployed, only add new ones. Those that are committed count as deployed.

**Code and texts**

- Code comments and documents are in English, commit messages in English or Japanese. The interface is only in Japanese, with the words of the [glossary](docs/ui.md#glossary). No other language in committed files.
- Do not edit generated files by hand: `.sqlx/`, `crates/server/openapi.json`, `crates/server/data/postal_codes.bin`, `web/src/api/schema.d.ts`, `web/public/*.png`, `web/dist/`.
- Every behaviour has a test. For login and permissions, the calculation of energy, the storage of data and the recovery after an interruption, also make sure that the test fails without the behaviour. Layout and appearance are checked by looking at the screens, at the widths of a phone and a PC.
- The web app loads nothing from other hosts, and a new library needs a good reason ([decisions](docs/architecture.md#decisions)).
- Conventional Commits, such as `fix(web): ...`. Do not wrap lines in the body.
- Change the documents together with what they describe. They say what the code cannot, and each thing once.

## Documents

- [docs/architecture.md](docs/architecture.md): goals, parts, decisions and their reasons, shape of the deployment. Read it first.
- [docs/device-protocol.md](docs/device-protocol.md): every property of the device and how certain its meaning is. For decoding and new values.
- [docs/collector.md](docs/collector.md): discovery, which device belongs to a home, buffer, clock, messages. For the collector and the intake of the server.
- [docs/data.md](docs/data.md): signs, energy, gaps, tiers, estimates. For everything that calculates or queries.
- [docs/security.md](docs/security.md): roles, sessions, passwords, links, identifiers. For every endpoint and everything about accounts.
- [docs/ui.md](docs/ui.md): rules of the screens and the glossary. For everything in `web/`.
- [docs/development.md](docs/development.md): environment, tests, generated files, migrations, releases.
- [docs/deployment.md](docs/deployment.md): installing, updating, backing up and restoring the server. For everything in `deploy/`.
- [docs/roadmap.md](docs/roadmap.md): what is open, what may come, what will not.

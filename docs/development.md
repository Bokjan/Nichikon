# Development

## What is needed

| Tool | Version | For |
|---|---|---|
| Rust | As in `rust-toolchain.toml`; rustup installs it with the targets | Everything but the web app |
| PostgreSQL | 18, from Homebrew (`postgresql@18`) or wherever `NICHIKON_PG_BIN` points | Server, tests with a database |
| Node.js, pnpm | As in `web/package.json` | `web/` |
| sqlx-cli | 0.9, see the first lines of `scripts/sqlx-prepare.sh` | Only for a change of SQL |
| cargo-zigbuild | any | Only for release builds and the deployment, and to check the collector for Windows |

Docker is not needed.

## Running everything

```sh
scripts/dev-stack.sh
```

This builds and starts the database, a simulated device, the collector, the server and the web app, and prints the address to open. On first use it makes up a user, a home and a collector; the password is in `.dev/stack/login.txt`. Ctrl-C stops everything. It can run only once at a time.

| Option | Effect |
|---|---|
| (none) | Vite serves the pages, so a change in `web/src` is seen at once |
| `--built` | The server serves the built pages, as in production. Only then do the Content-Security-Policy and the service worker apply |
| `--push` | With a key for notifications, which **then go to the real push services**. Without it, nothing can be sent, also if the environment has a key |
| `--weather` | Asks the **real Open-Meteo** for the weather of a home that has a postal code. Enter that of a public place, such as `1000001`. Without it, the weather is guessed |
| `--reset` | Begin with an empty database, for example after a change of a migration |
| `--history` | The same, with five years of made-up history (about 20 seconds more). It stays until the next `--reset` or `--history` |

Everything listens on this computer only and does not use UDP 3610, so **a real device never hears of it**. Vite passes `/api` on to the server and leaves `Host` unchanged, so that the [check of the origin](security.md#requests-from-other-sites) works as in production.

**The simulated device** (`crates/simulator`) answers with recorded values of the real one, whose identifiers are made up. It takes commands, to bring about every state of the pages, and answers in `.dev/stack/simulator.log`:

```sh
echo help > .dev/stack/simulator.in
echo "pv 3000" > .dev/stack/simulator.in        # generate 3,000 W
echo "load 1200 40" > .dev/stack/simulator.in   # a kettle: 1,200 W for 40 seconds
echo offline > .dev/stack/simulator.in
echo "set 02A501 D0 01" > .dev/stack/simulator.in   # without the grid; back with "restore 02A501 D0"
```

Use it for daily work and tests. The real device is only for questions about the device itself.

**Only a database**, for tests or for running a program by hand:

```sh
scripts/dev-db.sh start    # prints DATABASE_URL; its data is in .dev/postgres
scripts/dev-db.sh stop
```

`dev-stack.sh` uses the same PostgreSQL with a database of its own.

## Made-up history

`nichikon-history` fills a new home with years of data: seasons, weather, habits, modes, restraint, faults, times without the grid, gaps, disconnections, a device that did not answer, resets and a replaced device. It is a program of its own and not part of the server. `dev-stack.sh --history` calls it; `cargo run -p nichikon-history -- --help` lists the options.

- **It refuses every database that might be in use**, since dropping old data concerns all homes in it. The address has to be given on the command line (`DATABASE_URL` is ignored on purpose) and be on this computer, and no home may have data, a device or recorded events. There is no way around this.
- The same seed and end give the same result. In the last three weeks there is one of every kind of event, which makes them easy to find.
- Disconnections and a missing device are recorded only for the last 180 days, as in a home that is older than this feature. Every longer gap since then has one of them as its reason, and some disconnections have all readings. The members have last looked a week before the end, so some of it is new.
- It uses the code of the server for rollups and retention. Only the last two days have raw values.
- A period that contains the day of filling shows a replaced device.

## Checks and tests

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets
cargo test --workspace

cd web
pnpm check    # types, format, and whether the generated types are up to date
pnpm test
pnpm fix      # repairs the format
```

**Without `NICHIKON_TEST_DATABASE_URL`, the tests with a database are skipped** and only a line on standard error says so. Set it to the address that `scripts/dev-db.sh start` prints:

```sh
NICHIKON_TEST_DATABASE_URL=postgres://nichikon@127.0.0.1:54329/nichikon cargo test -p nichikon-server
```

The tests create the databases `nichikon_test_1` to `nichikon_test_4` on that server and empty them before use. What needs no database belongs into a unit test. A single test: add a part of its name. In `web/`: `pnpm test src/history/period.test.ts`.

- **Every behaviour gets a test.** For login and permissions, the calculation of energy, the storage of data, and the recovery after an interruption, also check that the test fails when the behaviour is removed: errors there are not noticed, or cannot be repaired later. Layout and appearance are checked by looking at the screens, at the widths of a phone and a PC.
- **No test reaches a real push service.** A server in a test knows none unless it is told to (`ServerConfig::push_services`), and then a made-up one on this computer (`tests/integration/push_service.rs`), whose browsers can decrypt. To look at the pages, replace `PushManager.prototype.subscribe` before they load, since a real one registers with the maker of the browser. The worker shows a message with `ServiceWorker.deliverPushMessage` of the DevTools protocol.
- **No test reaches the real weather service** either (`ServerConfig::weather_service`). The made-up one is the same as for notifications, with another name.
- **The installation of the collector** has ordinary tests with a made-up system, and `scripts/install-test.sh` for the download. `scripts/collector-service-test.sh` and `.ps1` install, update and remove a real service with a simulated device. They need an administrator, refuse a computer that has a collector, and run in `.github/workflows/collector.yml`, which can also be started by hand.
- **The scripts in `deploy/`** are tried by `scripts/deploy-test.sh`, with a made-up `docker` and `ssh` and a real PostgreSQL. After a change, run it with `dash` too, which is the shell of most servers.
- The code of the collector for the other systems is checked from here:

  ```sh
  cargo-zigbuild clippy --target x86_64-pc-windows-gnu -p nichikon-collector --all-targets
  cargo-zigbuild clippy --target aarch64-unknown-linux-musl -p nichikon-collector --all-targets
  ```
- Keep a run at about a minute, and random data small and with a fixed seed.
- Some tests guard rules across parts: `permissions.rs` and `permissions.test.tsx` (who may do what), `passwords.json` (the same password rule in server and web app), `text.test.ts` (numbers and units), `shades.test.ts` (colours), and one that compares `openapi.json` with the code.

## Generated files

Never edit these by hand. All of them are committed, except for `web/dist/`.

| File | Made from | Command |
|---|---|---|
| `.sqlx/` | SQL in the code, migrations | `DATABASE_URL=... scripts/sqlx-prepare.sh` |
| `crates/server/openapi.json` | Server code | `cargo run -p nichikon-server -- openapi > crates/server/openapi.json` |
| `crates/server/data/postal_codes.bin` | Postal codes of GeoNames, which are not in the repository | `python3 tools/postal_codes.py JP.zip`, see [SOURCES.md](../crates/server/data/SOURCES.md) |
| `web/src/api/schema.d.ts` | `openapi.json` | `pnpm --dir web run api` |
| `web/public/*.png` | `web/public/icon.svg` (`icon-tab.svg`, the simple one for tabs, is drawn by hand) | `pnpm --dir web icons` |
| `web/dist/` | `web/` | `pnpm --dir web build` |

### SQL and migrations

sqlx checks the queries when the code is compiled, against `.sqlx/`, so no database is needed for building. After a change of a query or a migration:

1. `scripts/dev-db.sh start`
2. `DATABASE_URL=<the address it prints> scripts/sqlx-prepare.sh`. It works in a database of its own and does not touch the development data.

- **Never change a file in `migrations/` that has been deployed, only add new ones.** The server refuses to start if one differs from what it has applied. Those that are committed count as deployed. A new one may be changed until then; begin anew with `scripts/dev-stack.sh --reset` then.
- **An added migration has to keep the data**, and an earlier version of the server cannot run after it ([going back](deployment.md#updating-and-going-back)).
- The server applies migrations when it starts, and `nichikon-server admin` does so too.
- The macros use `SQLX_DATABASE_URL` and not `DATABASE_URL`, so that running the server with a database does not make the build depend on it.
- After a change of `sqlx-prepare.sh`, run `scripts/sqlx-prepare-test.sh`.

### Changing the API

Change the code, then write `openapi.json` and the types anew, and add the endpoint to the [table of permissions](security.md#who-may-do-what). The document describes endpoints and fields, so descriptions belong into the comments in the code.

## The real device

`tools/nichicon_el.py` reads the device by hand, for the [open questions](device-protocol.md#12-open-questions). It only sends Get.

- **Never send Set**, with any program.
- **Only one program at a time can use UDP 3610.** Stop the collector first.
- Its output can contain identifiers. `dump` hides them unless `--show-ids` is given. The file that it writes, `tools/.nichicon_el.json`, has the real one and is ignored by git.

## Release builds

```sh
pnpm --dir web install && pnpm --dir web build
cargo zigbuild --release --target aarch64-unknown-linux-musl -p nichikon-server --features web    # or x86_64
```

The program is static and needs nothing from the system. The cryptography of rustls contains C and assembly, which needs a compiler for the target; `cargo-zigbuild` has one for all of them. The feature `web` puts `web/dist` into the server; without it, the server has no pages. For a build for this computer, use `cargo build --release`. `deploy/deploy.sh` does all of this and [brings the program to a server](deployment.md).

**The collector** is built by GitHub, each time on the system itself:

1. Raise `version` in `Cargo.toml`, build once so that `Cargo.lock` follows, commit both and push.
2. Push the tag `v<version>`. `.github/workflows/release.yml` refuses one that differs from `Cargo.toml`, builds and tests, and makes a draft of a release with the archives, the scripts and `SHA256SUMS`. If GitHub has no free Mac within 15 minutes, that job is cancelled; "Re-run failed jobs" is enough then.
3. Look at the draft and publish it. From then on, the commands on the settings page install this version.

Each archive has the licences of the libraries in it, collected by `cargo-about` with `crates/collector/about.toml`. A library with a licence that is not listed there stops the build.

## Conventions

- **Languages**: code comments and documents in English, commit messages in English or Japanese. The interface is in Japanese only, with the words of the [glossary](ui.md#glossary). No other language is committed.
- **Commits** follow Conventional Commits (`feat(web): ...`, `fix(collector): ...`). Paragraphs in the body are not wrapped, however long they are.
- **Documents** say what the code cannot: reasons, rules across parts, measured facts. Each thing is said once. Change them together with the code.
- **Examples** use the ranges for documentation (`192.0.2.0/24`, `example.com`). The repository is public: never commit addresses, identifiers, serial numbers, host names or credentials of anybody.
- `unsafe` is forbidden in the whole workspace.
- The licence is MIT, except for `crates/server/data/postal_codes.bin`, which is made from data of [GeoNames](https://www.geonames.org/) under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) ([SOURCES.md](../crates/server/data/SOURCES.md)). The licences of the libraries in the web app are collected by its build and shown under 「ライセンス」.

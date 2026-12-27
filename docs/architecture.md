# Architecture

Nichikon reads a home battery system (Nichicon ESS-T6XG1) in the local network, stores what it says on a server of its own, and shows it in a web app for phones and computers. Its users know the app as 「ひだまり」.

The names of the parts are `collector`, `server` and `web`. The programs are called `nichikon-collector`, `nichikon-server` and so on. In the code, a `site` is a home, and a `viewer` is a user with whom a home is shared. The interface has [words of its own](ui.md#glossary) for them.

## Goals

- Collect the data of the device in the home network, and show it in the browser wherever one is.
- Several users, by invitation only. Every user can add homes and let others see them.
- Live values: the device is read every second, and the average, lowest and highest power of every minute are kept.
- Keep the history for ever, with less detail for older data.
- Run the server in Docker in production, but need no Docker for development. The collector is one program that installs itself.

## Not goals

- **Controlling the device.** The collector can only send Get (`0x62`). The code for writing does not exist, so no mistake can change a setting of a battery.
- Native apps and electricity costs are not part of the first version. The [roadmap](roadmap.md) says what may come later and what will not.

## Parts and flow of data

```mermaid
flowchart LR
  subgraph home["Home network"]
    ESS["Battery system"] <-->|"ECHONET Lite<br/>UDP 3610"| COL["collector<br/>e.g. on a Raspberry Pi"]
  end
  subgraph srv["server (one process)"]
    ING["Intake"] --> HUB["Live values<br/>in memory"]
    JOB["Rollups, retention,<br/>events and notifications"]
    API["API for browsers"]
    HUB --> API
  end
  DB[("PostgreSQL")]
  ING --> DB
  JOB <--> DB
  DB --> API
  COL -->|"WebSocket over TLS"| ING
  API <-->|"HTTPS and SSE"| WEB["web (PWA)"]
  JOB -->|"encrypted"| PUSH["Push services of<br/>the browsers' makers"]
  PUSH --> WEB
  API -->|"middle of a cell of 5 km"| METEO["Open-Meteo"]
```

1. The collector reads the device every second and sends the raw values. Once a minute, it sends a reading that is kept and resent until the server has confirmed it. See [collector.md](collector.md).
2. The server decodes them, keeps the newest reading and the current minutes in memory, stores one reading a minute, and calculates rollups from these. See [data.md](data.md).
3. The web app watches a stream for the present, and asks for power and energy of a period for the history. See [ui.md](ui.md).

The code is one Cargo workspace and one web project in the same repository. [AGENTS.md](../AGENTS.md) shows its layout.

## Principles

- **The collector stays simple.** It finds the device, reads raw values and delivers them. It sends every property that can be read, except those that identify the device and the property maps, and the server decides what to store and what it means. So a corrected decoder or a new use of a property needs no update of the collectors in people's homes.
- **The collector opens the connection.** A home needs neither a public address nor an open port.
- **The server is a single process.** The live state is in its memory, without Redis or a message queue. Everything in memory may be lost in a restart: collectors and pages come back by themselves and say what is needed again. What nobody could say again is written down, such as [when a home was disconnected](data.md#events) and [what has to be told](data.md#notifications).

## Decisions

| Subject | Choice | Reason | Not chosen |
|---|---|---|---|
| Collector and server | Rust | Types for messages and properties make the compiler find cases that were forgotten. Little memory, which suits a Raspberry Pi | Go: easier builds and concurrency, but weaker checks by types |
| TLS | rustls | No dependency on OpenSSL, so one static binary runs everywhere | |
| Database | PostgreSQL | Monthly partitions can be dropped as a whole instead of deleting rows. `INSERT ... ON CONFLICT` handles resent readings and recalculated rollups. `jsonb` takes raw values that differ between models | MariaDB: no equal of `jsonb`, few extensions for time series. SQLite: no partitions, one writer. TimescaleDB: not needed at this size, can be added later |
| Collector ↔ server | WebSocket with JSON | One connection for readings and commands, which passes NAT and reverse proxies | MQTT: a broker and its permissions to manage as well |
| Server → browser | Server-Sent Events | Only one direction is needed | WebSocket |
| Web app | React, TypeScript, Vite, as a PWA | Static files, which are built into the server program | Next.js: rendering on a server is not needed |
| Delivery of the collector | One program for each system, from GitHub Releases, that installs itself as a service of the system | One command on a computer that somebody already has, also macOS and Windows | Docker: has to be installed first, and gets no multicast on macOS and Windows. Source code: needs a compiler. Packages (deb, Homebrew, MSI): one format and one place to keep for each |
| Charts | ECharts, only the parts in use | Has lines and bars, and can be loaded in parts | uPlot: smaller, but more to write |
| API | OpenAPI generated from the server code, types of the web app generated from that | Cannot drift apart, and also serves a later native app | Types written by hand |

More decisions that shape the whole:

- **Few libraries in the web app.** Only for routing, fetched data, typed requests and charts. No UI library, no web fonts, and nothing loaded from elsewhere: the app stays small, and no other service learns that it is used, except by notifications. The weather is fetched by the server.
- **Notifications and the weather need somebody else**, each only for those who want it. The server reaches both through one module that connects only to known hosts (`crates/server/src/outgoing.rs`).
- **Notifications**: a browser gets them only through the push service of its maker (Apple, Google, Mozilla, Microsoft). It needs no contract, the content is encrypted, and only who turns them on uses it. What the services learn is in [security.md](security.md#notifications). They are sent with the libraries for TLS that the collector has anyway, since the ready-made ones bring OpenSSL or dozens of others.
- **The weather** is that of [Open-Meteo](https://open-meteo.com/), which has the model of the Japan Meteorological Agency, needs no key or contract, and is free without commercial use. The server asks and not the browser, so the service learns nothing about the people who look, and one answer is enough for all of them.
  - It is asked **only while somebody looks** at a home with a postal code, at most every 15 minutes for each cell of about 5 km. There is no job and no table for it, and a restart forgets everything. The limits are in `WeatherTiming`.
  - Nobody waits for more than 3 seconds. If the service cannot be reached, refuses requests or has an error, it is left alone for 5 minutes, and longer each time, up to an hour. If only the answer for one cell is of no use, the same goes for this cell. The last answer counts for an hour.
  - The place comes from a [table of postal codes](../crates/server/data/SOURCES.md) in the program, so no other service is asked where a postal code is.
- **Permission is per home and person**, not per family or group. See [security.md](security.md).
- **No e-mail.** It would need an external service and its settings. Invitations and links for a new password are passed on by people.
- **Homes and accounts cannot be deleted** in the first version. This is why their number is limited.
- **Reports are calculated in the browser**, from the same answers as the history, and stored nowhere. So the two cannot disagree, late readings need no special treatment, and a corrected rule also applies to old reports.
- **The API document and the prepared queries are committed.** The web app can be built without Rust, the server without a database, and a change of the API can be seen in the diff.
- **The pages are part of the server program.** Nothing has to be deployed separately, and pages and API always have the same version. Without the feature `web`, the server builds without the web app.

## Deployment

How to do it is in [deployment.md](deployment.md).

**On a public server** run containers: the server, PostgreSQL, and Caddy, which fetches the HTTPS certificate. An existing reverse proxy can take the place of Caddy. The image only takes in a program that was [cross-compiled](development.md#release-builds) before, because a small server has too little memory for compiling. It is built on the server itself, so no registry is needed, and has nothing but the program in it.

- PostgreSQL is in a network of its own without a way to the internet. Only the server is also in the network of the proxy, and reaches the push services and Open-Meteo through it (HTTPS and DNS). Every name there begins with `nichikon-`: a service called `postgres` could be found in the shared network under the same name, and belong to another project.
- Docker keeps logs without a limit by default, so the compose files set one for each container.
- The health check asks the running server for something that needs the database. There is no endpoint for this, which strangers could use too.

**The reverse proxy** has to:

- append the address of its client to `X-Forwarded-For`, and be named in `TRUSTED_PROXY`, for the [limit of failed logins](security.md#passwords);
- pass on `Host` unchanged, as Caddy does by default. For old browsers, the server compares it with `Origin` to [recognise requests from other sites](security.md#requests-from-other-sites);
- send HSTS (`Strict-Transport-Security`), so that a browser never uses plain HTTP again after its first visit. The server does not know whether it is reached through HTTPS, so it does not send this itself;
- pass on WebSocket connections and `Authorization`, and not hold back the events of the stream. The server sends `X-Accel-Buffering: no` for that.

**Pages.** The compressed copies are made when the web app is built. Files with a hash in their name may be kept by browsers for a year, while the page, the service worker, the manifest and the icons are checked every time, so an update is seen at once. Every address of a page gives `index.html`, except below `/api` and `/collector`. A missing file gives 404, never the page: a browser with an old page would otherwise store HTML as a script. What is below `/assets/` or has a dot in its last part counts as a file, so **addresses of pages must not contain dots**.

**Stopping.** The server ends within 8 seconds, less than the 10 seconds after which Docker kills a container by default. What is being stored is finished. What was not confirmed is sent again by the collectors, and rollups and notifications continue after the start. If one of the jobs that should run for ever ends by itself, the server stops with an error, and Docker starts it again.

**At home** there is only the collector, without a database or pages, as a [service of the system](collector.md#installation). What it reads while the connection is down is buffered and sent later. It is built for Linux on arm64 and x64, macOS on arm64 and Windows on x64.

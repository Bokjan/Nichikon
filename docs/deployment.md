# Deployment of the server

How to install, update, back up and restore the server on a computer of its own or beside other projects. The reasons for this shape are in [architecture.md](architecture.md#deployment). The collector is installed at home, see [collector.md](collector.md#installation).

Everything is in `deploy/`. Two or three containers run on the server: `nichikon-server`, `nichikon-postgres` and, if there is no reverse proxy yet, `nichikon-caddy`.

## What is needed

- **On the server**: Linux on x86_64 or arm64, Docker Engine 25 or later with the plugins compose and buildx, and a user who may use Docker and log in with SSH. The containers take at most 0.9 GB of memory.
- **For notifications and the weather**, a way out for the server's container: DNS and HTTPS on port 443.
- **A public name** that leads to the server, such as `battery.example.com`. The login works only with HTTPS.
- **On the computer from which it is deployed**: what [release builds](development.md#release-builds) need.

## First installation

1. On your computer, with everything committed:

   ```sh
   deploy/deploy.sh somebody@battery.example.com
   ```

   This builds the program, copies it with the scripts into `~/nichikon` on the server, and builds the image there. The first time, it stops after making `~/nichikon/.env` with a random password for the database.

2. On the server, fill in `~/nichikon/.env` for one of the two [entrances](#entrance). Then start with the command that was printed:

   ```sh
   cd ~/nichikon && ./start.sh <version>
   ```

3. Only behind a shared proxy: add the block for this server there.

4. Create the first administrator. The command asks for the password:

   ```sh
   docker compose exec nichikon-server /nichikon-server admin create-user --admin <name>
   ```

5. Open the address in a browser, log in and add a home.

6. Set up the [daily backup](#backup-and-restore).

All commands with `docker compose` have to be given in `~/nichikon`, because `.env` says there which files belong together.

## Entrance

**A proxy that other projects use too** (`compose.edge.yaml`). It has to be a container in a Docker network. The server joins this network, and nothing else of Nichikon does.

```sh
COMPOSE_FILE=compose.yaml:compose.edge.yaml
EDGE_NETWORK=<name of the network>
TRUSTED_PROXY=<its addresses, such as 192.0.2.0/24>
```

`docker network inspect --format '{{range .IPAM.Config}}{{.Subnet}} {{end}}' <name>` prints the addresses. With Caddy, the block for this server is that of `deploy/Caddyfile`, with the public name in place of `{$DOMAIN}`. What another proxy has to do is in [architecture.md](architecture.md#deployment).

**A Caddy of its own** (`compose.caddy.yaml`), if nothing else uses the ports 80 and 443. It gets its certificate by itself.

```sh
COMPOSE_FILE=compose.yaml:compose.caddy.yaml
DOMAIN=battery.example.com
```

The network of this Caddy has fixed addresses, which the server trusts without a setting.

**With a shared proxy, `TRUSTED_PROXY` has to be right**, or the [limit of failed logins for each address](security.md#passwords) does not work. The log then says `requests come through a proxy that is not trusted`. If the server itself cannot tell visitors apart, because its Docker network has no IPv6 but its name has an IPv6 address, those visitors only have the limit for each name.

The network of a shared proxy also is the server's way out, which [notifications](#notifications) and the [weather](#weather) need. `docker network inspect --format '{{.Internal}}' <name>` has to say `false`.

## Settings

`.env.example`, which each deployment brings along, explains what can be set. To change one, write the line into `.env` and run `./start.sh <version>` with the version that is running. `docker compose restart` is not enough.

**Shorter times for keeping data delete what is older for good**, at once and by whole months.

## Notifications

`start.sh` adds `VAPID_PRIVATE_KEY` to `.env` if there is no such line, with the first version that knows it. The key says to the push services who sends, and each browser is registered for it.

- **Keep it.** With another one, a device gets nothing until the app has been opened on it again. It is not in the backups of the database, so take the line along to a new server.
- To have no notifications, leave the line empty: `VAPID_PRIVATE_KEY=`. After a change, run `./start.sh <version>`.
- 「テスト通知を送る」 in 「アカウント」 → 「通知」 shows whether messages get out. If not, the log says which push service has refused them and why, or that it cannot be reached.

## Weather

For homes whose owner has entered the postal code, the server asks [Open-Meteo](https://open-meteo.com/), without a key or a registration. What it sends is in [security.md](security.md#where-a-home-is).

- To turn this off, add `WEATHER=off` to `.env` and run `./start.sh <version>`. The weather is then guessed for every home.
- **It is free only without commercial use** ([terms](https://open-meteo.com/en/terms)), up to 10,000 requests a day. The server makes at most 200 an hour for all homes together, which is enough for 50 places that are watched all the time.
- If the service cannot be reached, the log says `no weather from the service` and why, once for each attempt after a pause of 5 minutes to an hour. Until then, the weather is guessed.

## Updating and going back

```sh
deploy/deploy.sh somebody@battery.example.com     # on your computer
cd ~/nichikon && ./start.sh <earlier version>     # on the server, to go back
```

The version is the commit. `docker compose ps` shows it as part of the image, and `docker image ls nichikon-server` shows all that can be started. Delete old ones with `docker image rm nichikon-server:<version>`.

`start.sh` makes a backup, starts the version and waits until it is healthy. Without a backup, it changes nothing. If the version does not work, it shows the log and how to go back to the last one that became healthy, but does not go back by itself.

**After a new migration, an earlier version refuses to start**, because it does not know the database. Repairing it with a newer version loses nothing, so prefer that. Otherwise, all readings since the update are lost:

1. Give the backup from before the update another name, such as `mv backups/<file> backups/keep.dump`. The next step makes one more backup, which could delete it as the oldest.
2. Start the earlier version, which fails.
3. Run `./restore.sh --replace backups/keep.dump`.

PostgreSQL gets its corrections with `docker compose pull nichikon-postgres && docker compose up --detach`. A Caddy of its own faces the internet and needs them too: `docker compose pull nichikon-caddy && docker compose up --detach`. Neither `deploy.sh` nor `start.sh` does this.

If `Caddyfile` has changed, `start.sh` has this Caddy start again with it.

**A new major version of PostgreSQL** cannot use the old data, and the image refuses to start as long as it finds any in its volume. So it gets a second volume:

1. In `deploy/compose.yaml`, raise the version of the image and give the volume a new name in both places, such as `postgres-19` instead of `postgres`. Commit.
2. On the server, run `docker compose stop nichikon-server`, so that nothing is stored after the backup. Collectors keep their readings.
3. Run `deploy.sh`. It makes the backup with the old version, and starts the new one with an empty volume.
4. On the server, restore the newest backup with `./restore.sh backups/<file>`. Until then, the server does not know the collectors, so they keep their readings. It can take up to an hour until they try again.
5. **Look at the history in the browser before deleting the old volume** with `docker volume rm nichikon_postgres`. Up to then, one can go back with the old `compose.yaml`; readings that were stored in the new volume are not in the old one.

## Backup and restore

```sh
15 3 * * *  $HOME/nichikon/backup.sh >>$HOME/nichikon/backups/backup.log 2>&1     # crontab -e
```

Create `backups/` by calling `./backup.sh` once by hand. Every backup is read completely after it was written. The newest 14 are kept, whatever their age. Backups made by hand or before an update count too, so several updates in a day use up places. If the new one failed or has far less in it than the last one, none is deleted and the exit code is not 0. Of files that look as if data was missing, only the newest is kept, as `.suspicious`. Files with other names are never deleted, so renaming a backup keeps it for good.

**The files contain everything that the server knows** about homes and accounts, though no password or token that could be used. Only their owner can read them. They are on the same disk as the database, so copy them to another place regularly.

```sh
./restore.sh --rehearse backups/<file>    # try it in a second database, while the server runs
./restore.sh backups/<file>               # on a new server, after its first start
./restore.sh --replace backups/<file>     # replace what is there
```

The former database is kept under another name until it is deleted with the command that is printed, so there has to be space for both. **What was withdrawn after the backup is valid again**: sessions, credentials of collectors, sharing. Look through these afterwards.

## Logs and what to watch

- `docker compose logs --since 1h nichikon-server`. Docker keeps 50 MB of the server, 30 MB of PostgreSQL and 50 MB of Caddy.
- `docker compose ps` says `unhealthy` if the server does not answer or has lost its database. Docker does not restart it for that, and the server recovers by itself when the database is back.
- Failed logins and refused collectors are logged with the address from which they came, at most 10 lines a minute for each of the two.
- The space on the disk, with `df -h`, and the date of the newest backup.

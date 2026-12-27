# Security

What everybody may do, and the rules that protect it. The complete table of every endpoint and kind of user is `TABLE` in `crates/server/tests/integration/permissions.rs`, which is checked with real requests. The same for the addresses of the pages is in `web/src/permissions.test.tsx`.

## Who may do what

Permission is given for each home. There are no groups such as a family.

| Role | May |
|---|---|
| Owner (`owner`) | See the home, change its settings, say where it is, issue and revoke credentials of collectors, register and release the device, invite others and stop sharing |
| Viewer (`viewer`) | See the present with the weather, the history and what has happened, and leave the home |
| Administrator | Invite users to the server, list the users, issue links for a new password. **Does not see anybody's home** |

- Every user can add homes and owns them. An owner cannot leave, because nobody would be left to manage the home.
- **Sharing is personal, one way, and is not passed on.** If C shares a home with A, B of the same family does not see it, and C does not see the home of A.
- What somebody has already seen of 「お知らせ」 is kept for each member, ends with the membership and is told to nobody else.
- Of what somebody wants to be notified is also only their own matter.
- Only the owner knows with whom a home is shared. A viewer learns the name of the owner, but not that there are other viewers.
- **The serial number and other details of the device are only for the owner.** Viewers get only the fields in the list of the permissions test, so a new field needs a decision there.
- What exists stays hidden: whoever may not see a home gets 404, just as if it did not exist or the ID could not be read. A viewer who uses something for owners gets 403, since they know the home. IDs of credentials, devices, viewers and invitations are always looked up together with the home.

**A new endpoint** takes one of the arguments that check permission (`crates/server/src/api/mod.rs` says which) and gets a line in `TABLE`. Tests fail if one is missing there or in `openapi.json`.

### Limits

Homes and accounts cannot be deleted, so nobody may be able to fill the database.

| What | Limit |
|---|---|
| Homes that a user owns | 10, each with a different name |
| Credentials of a home | 10 valid ones; about 10 revoked ones are kept for `admin list` |
| Viewers of a home, including open invitations | 20 |
| Open invitations to the server for each administrator | 20 |
| New accounts through invitations to homes | 20 in 30 days for a user **and everybody whom they have invited, directly or not** |
| Streams that a user has open | 20 |
| Browsers of a user that get notifications | 20; with more, the oldest one goes |
| Test notifications of a user | 10 in 15 minutes |
| Postal codes that a user sets, for all homes together | 10 in 24 hours; removing one is always possible |

- The limit for new accounts is counted for the whole chain, since each new account could otherwise invite 20 more. An administrator starts a new chain and has no limit. So one person can use up the share of the others. That is accepted: an administrator can always help, and the message says so.
- Open invitations count, so whoever has been invited never meets a limit.
- Names of homes have 1 to 50 characters. They must not contain control characters or characters that change the direction of text, and must contain something visible. Two names of one owner that differ only in invisible characters count as equal, because nobody could tell the homes apart.

## Sessions

- The cookie contains 256 random bits, and the database only their SHA-256. A slow hash is not needed for a value of this length.
- It is called `__Host-nichikon_session`, with `HttpOnly`, `Secure`, `SameSite=Strict` and `Path=/`. The prefix keeps other hosts of the same domain from setting it.
- It ends 90 days after the last use. The use is written down, and the cookie sent again, at most once an hour.
- **Every login creates a new session** and deletes the one that the browser had, so a cookie planted by somebody else is worth nothing afterwards.
- `--insecure-cookies` is for development only: it removes `Secure` and the prefix.
- **Lost permission takes effect at once**, also for open streams: after a logout, a new password, the end of sharing, or leaving a home. The change and the message to the streams are made in a task of their own, so a request that is broken off cannot leave one without the other. Changes by commands are noticed when a stream ends, after 5 minutes at most. A request that was already being answered may still finish within its 15 seconds. What an open page has already fetched disappears within a minute.

The browser has rules too, because several tabs share one cookie:

- Fetched data belongs to a login and is thrown away at the logout and with a 401. Tabs tell each other, and check who is logged in whenever they become visible. Nobody may see the data of the user before.
- Login, logout, setting a password and creating an account all replace the cookie. **A tab sends only one of them at a time and never breaks it off**, since it would not be known which cookie is left. A logout waits for its turn and hides the page at once. Anything else is refused with a message, not dropped silently.
- Running requests are cancelled before a login or logout, so that a late answer cannot bring the old cookie back.

## Requests from other sites

A request that changes something is accepted only if `Sec-Fetch-Site` is `same-origin` or `none`, or, without that header, if `Origin` has the same host and port as `Host`. With neither, it is not from a browser. This is the method of Go's `http.CrossOriginProtection`. It also applies to login and logout. Together with `SameSite=Strict`, bodies only as `application/json` and no CORS headers, no CSRF tokens are needed.

The Content-Security-Policy only allows what comes from the server itself, without `'unsafe-inline'`. So `style` attributes in HTML do not work; styles set by scripts do.

## User names

- **Upper and lower case are different**: a name is kept and shown as it was typed, and a login has to match it exactly. Names from before the migration `0004` are in lower case.
- **No two accounts may differ in case alone**, or somebody could pass for somebody else. The second one is told that the name is taken.
- The login never says that only the case is wrong, since this would tell that the name exists. Its message mentions case for every failure. Only the commands of `nichikon-server admin` say which name there is.
- A user cannot change the name. An administrator of the server can, with SQL; logins and homes stay:

```sql
UPDATE users SET username = '<new name>' WHERE username = '<present name>';
```

## Passwords

- **8 to 1,024 characters, and at least 3 of 4 kinds**: upper case letters, lower case letters, digits, and the 32 ASCII symbols. Nothing else is allowed, such as spaces, accents or full-width characters. They cause an error and are never removed or converted silently.
- The rule is the same everywhere and is decided by `check_password` in `crates/server/src/accounts.rs`. The web app checks it before sending. Both are tested with `crates/server/tests/passwords.json`, so they cannot drift apart. An old password that breaks the rule still works for logging in.
- Hashed with argon2id. Each needs 19 MiB and one processor, so only 2 are calculated at a time. Whoever waits for more than 5 seconds gets 503.

**Guessing**

- After 10 failures in 15 minutes, a user name has to wait, also with the right password. Each spelling counts for itself, because only one of them can be the right one. Names that do not exist are treated the same, take the same time and get the same answer, so nobody learns which names exist. Somebody else can block a login in this way, but not a browser that is logged in.
- Wrong present passwords when changing the password are counted separately, for each user. So neither can block the other.
- **After 30 failures in 15 minutes, the address has to wait**, whatever the names were, so that nobody can try a few common passwords with many names. That is far more than a family behind one address needs. IPv6 addresses count by `/64`, which is what one customer has. A successful login neither counts nor forgives anything, or somebody with an account could go on for ever.
- The address is taken from `X-Forwarded-For` only if the request comes from a proxy that is named with `--trusted-proxy`, and there from the right, up to the first address that is no such proxy. Everything further left can be made up by the client.
- **If it is not known who is behind a proxy, there is no limit for the address**, since a stranger could otherwise lock out everybody. This is so if a trusted proxy does not name its client, and if a proxy with a private address has not been named to the server, which then warns once in the log. A forgotten proxy with a public address cannot be told from an attacker who sends the header, so all its visitors do count as one.
- Changing the password and using links have no limit for the address: the first needs a login and has its own limit, and nobody can guess the token of a link.
- Failures are only in memory, for up to 10,000 names and as many addresses. Those with the fewest failures are forgotten first, and those at the limit never.

**A new password** ends all sessions of the user and starts a new one in this browser. It also withdraws every open invitation that the user has issued, their own link for a new password, and the links that they have issued as an administrator. Whoever got into an account must not keep a way back in.

- Viewers and credentials of collectors stay. The server cannot know which of them the user wants, and measuring would stop until somebody has set up the collector again. The page tells the user to look through them after a link was used.
- A login checks in the same transaction as the new session whether the password is still the one that was checked, and invitations and links check whether the session is still valid. Both lock the row of the user first, so nothing slips in beside a change.
- A wrong present password gives 403. A 401 always means "not logged in".
- Logging out all other devices needs no password, since it can do no harm. There is no list of sessions: neither browser nor IP address is stored in the database, so nobody could tell them apart.

## Notifications

- **A browser is registered for a login**, and the database deletes it together with the session. So a logout, a new password or 90 days without use end its notifications without any further code. Directly before each message it is asked once more whether the login is valid, the user may see the home and wants to know. Everything that sends has to use `usable_push_subscriptions` (migration `0008`).
- An address belongs to the login that has registered it last. A login can have several, since Safari on a Mac shares its cookies with its web app in the Dock.
- **The address and the keys of a browser never go out again**, not in answers, logs or errors: with the address, one can bother a push service, and one of the keys is a secret. A page finds its own by the SHA-256 of the address.
- **The server goes to an address that a browser has given**, so only the known push services are accepted (`crates/server/src/push/address.rs`), over HTTPS on port 443 and with a public IP address. Redirects are not followed.
- **What a push service learns**: that this server, which it knows only by its key and its IP address, sends something to a browser, and when. Not what: the text is encrypted for the browser, all messages have the same length, and the field for replacing an earlier one is a hash. As the contact that it asks for, it gets the address of this repository.
- **The key of the server** (`VAPID_PRIVATE_KEY`) is only in the environment, never in the database or in a backup, and has no option, since everybody on a computer can see those. Without the key, the addresses in a backup are of no use.
- The origin that the page sends has to be that of the request. It makes the link in the message, which only the same browser gets, so the server still needs no address of its own.
- **Whoever sees the lock screen sees the name of the home and what has happened.**

The browser keeps who has turned notifications on there, as a salted hash of the name, so that they come back with the next login of the same user, and not for anybody else. A logout also removes the subscription in the browser and closes what is still shown.

## Where a home is

The owner can enter the postal code, all 7 digits, for the weather and for where the sun and the moon are. It says nearly where somebody lives, so:

- **Only the owner can read or change it** (`/sites/{id}/postal-code`). It is not part of what is told about a home, not even to its owner, so that no other answer can show it by accident.
- It is never in logs, errors or addresses. The log says only that it was changed. The types for it and for its place show nothing when they are printed.
- **The weather service gets the middle of a cell of 0.05°**, which is about 5 km, whenever the server asks. Not the postal code, the home or the user, and no name of this project: the request has no `User-Agent`. It sees the IP address of the server, and [keeps its logs for 90 days](https://open-meteo.com/en/terms).
- Everybody who sees the home gets its position for the sun and the moon in **whole degrees**, a square of about 100 km. **On small islands, that says more**: of the 95 squares with postal codes, 8 have only one or two cells, so there a viewer knows the place to about 5 km.
- **A viewer who wants to know the cell can find it out.** Its weather can be compared with that of other places. And the answer comes faster if somebody has looked at a home in the same cell within the last 15 minutes: so whoever enters postal codes for a home of their own learns for each of them whether that is so. A square has 61 cells in the median and 373 around Tokyo. Therefore a user can only set 10 postal codes in 24 hours, which makes it a matter of days or weeks instead of minutes. It is faster with several accounts, or if the server is restarted, which forgets the count. The rest is accepted, because homes are shared with people whom the owner knows. Users without a share learn only that somebody has looked at some home in a cell, and not whose it is.
- The connection follows the same rules as that for notifications: only the known host, HTTPS with a checked certificate, a public IP address, no redirects, and limits for time and size.
- If the requests of an hour are used up, the weather of all others is guessed for some time, and nothing else happens.
- The database has only the code, and so do the backups. The place is looked up in a [table that the server has built in](../crates/server/data/SOURCES.md), so nobody is asked for it.

## Links for invitations and new passwords

| Link | Issued by | Valid | Effect |
|---|---|---|---|
| Invitation to the server | Administrator | 7 days, once | Create an account |
| Invitation to a home | Its owner | 7 days, once | See the home, with a new or an existing account |
| New password | Administrator, or `nichikon-server admin reset-password` | 24 hours, once | Set a password, log in. Only the newest link of a user works |

- **The token stands behind the `#`**, which browsers do not send, so it does not get into the log of the server or a proxy. The page removes it from the address bar, keeps it only in memory, and sends it in the body. The database has only its hash.
- Unknown, used, withdrawn and expired links all give `invalid_link`. Looking at one does not use it up, and neither does a failed attempt. There is no limit for attempts, because 256 random bits cannot be guessed, and a password is hashed only after the link has been found valid.
- **A link works only as long as its issuer has the right to issue it**: as an owner, or as an administrator. One issued by command belongs to nobody and stays valid until it expires.
- An issued link cannot be shown again, only withdrawn and replaced. If it has been used already, withdrawing gives 404, and the page must not say that it was withdrawn.
- Issuing an invitation does not ask for the password again, because whoever joins appears in the list of the owner and can be removed at any time.
- Accepting as a user who is logged in sends the name shown on the page. If somebody else has logged in meanwhile in another tab, it is refused (`other_user`).
- The issuer can add a note to an invitation, to know later whom it was for. The invited person never sees it, but does see the name of the issuer and of the home.
- After sharing has ended, an open invitation could still lead back, so the page points it out.
- With a valid invitation, one can find out whether a user name is taken. This cannot be avoided when people choose their names, and is accepted.
- Whoever has invited an account is recorded and shown to administrators, because owners can bring in people too.
- The server does not know its public address and never makes a link from the `Host` header, which could be forged. The command prints only the path, and the pages use the address that the browser has open.

## Administrators

`nichikon-server admin create-user --admin` is the only way to become one. To take the right away, there is only SQL, because it is rarely needed. The right ends at once, and their open invitations and links stop working. They work again if the right is given back before they expire. Everybody whom they had invited then counts as one chain for the [limit of new accounts](#limits).

```sql
UPDATE users SET is_admin = false WHERE username = '<name>';
```

- The list of users shows names, the date of registration, and who invited whom. It does not show homes or the last use, which are private.
- **An administrator can get into any account with a link for a new password.** Without e-mail, nothing can prevent this. The user notices only that all devices are logged out and the password does not work any more. Therefore the account page says when the password was set and whether that was done with a link, and what to do if it was not the user. The IDs of the administrator and the user are logged. Make only people administrators who are trusted with that.

## Credentials of collectors

- A credential belongs to one home. It can only send readings, never read any. It is `nkc_` and 256 random bits, is shown once, and is stored as a hash.
- It can be revoked at any time, which ends its connection at once, also with the command. PostgreSQL passes the message on to the server, which also checks regularly in case one was lost.
- **The command shown on the pages never contains the credential**; the program asks for it without showing it. So it does not get into the history of the shell or the list of processes, nor into the definition of the service. The [installed service](collector.md#installation) has it in a file that people without the rights of an administrator cannot read. On Linux, only root can, and systemd passes it on (`LoadCredential`). On Windows, the service has an account of its own. On macOS, it runs as `nobody`, so **other services that run as `nobody` can read it too**, and write the data of the collector.
- **Nothing that another account could have prepared is trusted.** The installer gives away only directories that it made itself, never what is in them and never through a link: otherwise a link to a file of the system would be enough to get that file. On Windows, everything is below `%ProgramFiles%`, because every user can create folders in `%ProgramData%` and would keep rights in them.
- **The program from GitHub** is compared with the checksums of the release before it is started. They are from the same place, so this only finds damaged downloads. Whether a file was really built from this repository can be checked with `gh attestation verify <file> --repo Bokjan/Nichikon`. The programs are not signed for macOS or Windows, which would cost a yearly fee.
- The collector refuses plain HTTP to another computer unless `--allow-insecure-server` is given, because everybody on the way could read the credential.

## Identifiers and logs

- The identification number (`83`) and the serial number (`8D`) identify a device. On the server they are stored only with the device, and the identification number of the last refused device with the home; never with readings, and never logged. What the collector keeps is in [collector.md](collector.md#which-device-belongs-to-a-home). The serial number is shown only to the owner. See also [device-protocol.md](device-protocol.md#6-recognising-the-device).
- Never in logs, errors or addresses: passwords, tokens, cookies, `Authorization`, and user names of failed logins, because people type their password into the wrong field.
- The IP address of a client is logged only with a refused login or collector, to find out who is guessing. Of each of the two, there are at most 10 lines a minute and one that says that there were more, so that strangers cannot push everything else out of the log.
- Details of internal errors are only in the log. Answers have a stable `code`, on which the pages rely, and never on a text.
- Answers of the API are never cached (`no-store`). The request body is limited to 16 KiB, and an answer has to begin within 15 seconds.
- **The device itself has no protection at all** in the home network. See [device-protocol.md](device-protocol.md#3-communication).

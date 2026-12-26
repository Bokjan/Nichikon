# Collector

The collector runs in the home network, reads the device and delivers the raw values to the server. The format of the device is in [device-protocol.md](device-protocol.md). `nichikon-collector --help` lists the settings.

## Installation

The settings page shows the commands for each system. `scripts/install.sh` and `install.ps1` download the program of the latest release, compare its checksum and start `nichikon-collector install`, which does everything else: it asks for the credential, puts the files in place, registers the service, and waits up to 30 seconds for the server to accept it.

| | Linux (systemd 247 or later) | macOS | Windows |
|---|---|---|---|
| Service | unit `nichikon-collector` | LaunchDaemon `io.github.bokjan.nichikon-collector` | service `NichikonCollector` |
| Runs as | a user that exists only while it runs (`DynamicUser`) | `nobody` | the virtual account of the service |
| Program `nichikon-collector` | `/usr/local/bin/` | `/Library/Application Support/Nichikon Collector/` | `%ProgramFiles%\Nichikon Collector\` |
| `settings`, with the credential | `/etc/nichikon-collector/` | beside the program | `private\` beside the program |
| Data | `/var/lib/nichikon-collector/` | `data/` beside the program | `private\data\` |
| Log | `/var/log/nichikon-collector/` | `/Library/Logs/Nichikon Collector/` | `private\log\` |

- **Updating is installing again.** Settings that are not given stay, so `install --device-ip <address>` changes only that one, and `--device-ip auto` takes it back. The credential stays too as long as the server is the same. `settings` has one option in each line and can also be edited, followed by a restart.
- **Address and credential are in one file**, which is replaced as a whole. So not even a power cut can bring the credential of one server to another. `--allow-insecure-server` is only remembered for the same address, and only as long as that has no https.
- **The log** has at most 4 files of 1 MB each: `collector.log`, and `collector.1.log` to `collector.3.log`, the oldest. The program does this itself on every system, because the journal of systemd has no limit for a single service. The journal gets what systemd says, and what happens before the log can be opened. A full disk costs the log but does not stop the collector. Started by hand, it writes only to the terminal.
- **`uninstall` keeps readings that have not been sent**, and says where they are. A later installation sends them, so its credential has to be for the same home. `--delete-data` deletes them.
- A first installation that fails is taken back. If an update fails, the old program, settings and definition of the service are put back and started again; if that fails too, it says that the collector is stopped. Ctrl-C has no effect during these steps, so no command of the system may take longer than 3 minutes. An installation or removal that is interrupted in another way can be repeated.
- There is one service for each computer. A second home on the same network needs a second computer, since UDP 3610 can be used only once.
- **UDP 3610 is needed exclusively**, so the collector cannot run beside the ECHONET Lite integration of Home Assistant.
- **The firewall** has to let in UDP 3610. Connection tracking in Linux does not take an answer to a multicast request for part of an established connection, so a firewall that refuses by default hides the device. On Windows, the installation adds a rule for this program and the local network. On Linux and macOS it changes nothing.
- On macOS, the program is not in `/usr/local/bin`, which belongs to the user after an installation of Homebrew for Intel. A daemon of launchd may use the local network without asking ([TN3179](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy)). An agent of a user would need a permission that can only be given on the screen.

## Finding the device

The device is recognised by the ECHONET Lite identification number of its node profile (`83`), never by its IP or MAC address, which can change. The search has three steps and ends as soon as the known device has answered:

1. **The last address.** The answer has to have the known identification number, since the address may belong to something else by now.
2. **Multicast.** One Get for `D6`, `8A` and `83` of the node profile to `224.0.23.0`.
3. **One by one.** The same request to every address of the subnet, since some networks do not deliver multicast. In a large subnet, only about 1,000 addresses around the own one and the last known one are asked.

A node that answers only a part of the three properties is asked again for the rest, because values may be missing while a device is starting (not observed so far). A node that does not give `83` is not taken for a different device.

`DEVICE_IP` sets the address by hand; nothing is searched then.

- **Pauses.** If nothing is found, the next search is after 1 minute, then after twice as long each time, up to an hour. A device that has never been found is searched for every minute during the first 15 minutes, because somebody is probably installing it. The same holds after the device was changed or taken away by the server. A known device is also asked at its last address every minute, so it is noticed soon after its power is back.
- **Network interface.** The interfaces are chosen from the list of the system: running, with a private address, no tunnels, and no bridges of containers or virtual machines. Those that can broadcast are preferred. The routing table only decides the order, because on Linux it may point to a VPN or have no default route. If several are left, such as cable and Wi-Fi, all are searched. `INTERFACE_IP` restricts the search to one.
- **Duration.** The requests are 5 ms apart. On a Raspberry Pi 5 with a cable, 1,022 addresses took about 9 seconds and 2,046 about 15, 1 to 2 seconds longer than calculated. This nearly fills the ARP table of the kernel (1,024 entries by default), but it did not overflow. After 30 seconds more than planned, the rest is given up and logged.

## Which device belongs to a home

**A home has one device, and a device belongs to one home.** The server decides, and the collector only remembers its device in `device.json`.

- **The first device** that a collector reports as found is taken without a question. Every later one has to be registered by the owner. So a device that has just been released, or one of the neighbours, cannot register itself. The owner is shown model and serial number of the first one and can release it.
- `hello` only says which device the collector remembers, not that it is there. The first device is therefore registered with a `status` of `found` or `ip_changed`, never with `hello`.
- **A device of another home is refused.** The first home on the whole server wins, so a used device has to be released there first. The owner only learns that it belongs to another home, and the collector learns nothing. `nichikon-server admin list` shows which home it is.
- **If several devices are found at the start**, the collector uses none and reports `several_devices_found`. It cannot choose, and the serial numbers of the neighbours should not be shown. The owner has to choose one with `--device-ip`.

**Replacing a device.** If the known device does not answer and another one is found, the collector reports `other_device_found`. The owner compares the serial number and confirms, and only then does the server change over, in one transaction, and tell the collector with `switch_device`. Nothing is written to a device.

- **Lost messages do no harm.** At every `hello`, every `status` and every change of the device, the server compares the device of the collector with that of the home, and sends `switch_device` if they differ. This depends only on the database and the last message, so it also works after a lost connection and with two collectors.
- The request of the page names what it was looking at, so an outdated page can neither register nor release the wrong device (`device_changed`). While another collector still reads the present device, it cannot be replaced. A device that belongs to another home cannot be registered (`device_elsewhere`), and the old one stays.
- Other devices that were found are kept in the memory of the server only, up to 16 minutes after the connection is lost. A refused collector returns within 15 minutes and reports them again.
- It can take up to an hour until a new device is found. Restarting the collector makes it search at once.

**Releasing a device** is for one that has moved, is given away, or was the wrong one. The owner does it in the settings, or an operator with `nichikon-server admin release-device --site <ID>`. The collector then stops reading it and searches for others. If there are none, it reports the released one again, so a mistake can be undone.

- `device.json` is not deleted, and nothing is remembered as forbidden. After a restart, the collector reports the device again and the server refuses it again. An old decision in the collector can never stand in the way.
- **Readings of a released device** that are from before the release are stored, even if they arrive late. Later ones are confirmed and thrown away, because they are not of this home, until the collector reports the new device. Two consequences are accepted: after a release by mistake, the readings up to the new registration can be lost, but not their energy, because the counters go on. And if a collector reconnects with a new device, unsent readings of the old one count for the new one, since a reading does not say where it is from.
- Readings already stored stay in the history, also those of a wrong device. The server cannot know whether they may be deleted, so the page says so before.

**Old collectors** that do not know `switch_device` do not have `can_switch_device` in `hello`. The server does not send it to them, and refuses the connection if they use the wrong device. The page then says to update the collector.

## Reading

| Reading | When | Delivery |
|---|---|---|
| Stored | Every 60 seconds, at the full minute | Kept until confirmed, sent again if necessary |
| Live | As the server asks, every second by default | Sent once, never kept. None if the server does not ask |

24 properties are required for the present state and the energy (`REQUIRED_PROPERTIES` in `crates/protocol/src/properties.rs`). Every reading asks for them, with one request for each of the three objects. Stored readings then add everything else that the device can give, with one more request for each object, so that the server has it if it turns out to be useful. The real device gives 94 values in all: 47 of the battery, 30 of the solar object and 17 of the PCS.

- **The shortest interval is 1 second**, whatever the server asks, to spare the device. The three requests take it about 30 ms, 3 % of the time. A live reading that would start less than a second before the full minute is left out, so a minute has 59 readings and not 60 (`schedule.rs`).
- **Never included:** the identification and serial numbers (`83`, `8D`), the property maps (`9D`, `9E`, `9F`) and the node profile.
- **The rest must never cost or delay a required value.** It is asked for only after the required ones have been dealt with, within the first 10 seconds of a reading, and is broken off when the next live reading is due. What was read by then is kept.
- **Missing values** are asked for again with smaller requests in the same reading, at most 8 more. Only if that was necessary three times in a row do the next readings begin with smaller requests, since a lost packet looks just the same. Whether the device really has such a limit is tried again after a minute, and then less and less often, up to an hour. A required property without a value stays in every request, so it is recorded again as soon as it is back.
- **One bad object must not cost the values of the others.** Every object is asked once before anything is asked again. One that is silent three times in a row is left out of the live readings.
- The rest is found with the property map (`9F`), which is read again once a day and after an interruption, because a firmware update may change it. Properties without an answer are set aside and tried now and then. A device with many of those can need hours until everything has been read; the real one has none. `plan.rs` and `rest.rs` describe the methods.

**A device that is off is not asked every second.** If no object answers, the collector checks with the identification number whether the device is still there. After about 12 seconds and 4 requests without an answer it counts as lost, and is asked only once a minute. A single lost packet does not end the live readings.

**Model and serial number** (`8C`, `8D`) are read when the device is found, and again about once an hour as long as one is missing. The serial number is that of the PCS, then of the solar object, then of any other. One without letters or digits, or with characters that cannot be printed, counts as none. It is never logged.

## Commands for live readings

The server asks every connected collector for live readings all the time, whether or not somebody is watching. A single reading a minute would miss short loads such as a kettle, and show too low a highest power.

- **A command ends after 60 seconds** and is renewed every 30. If the server disappears, the collector returns to one reading a minute by itself, so there is no message to stop.
- **`--reading-interval-secs`** (`READING_INTERVAL_SECS`) of the server sets the interval for all homes: 1 to 30 seconds, or 60. If the device turns out to suffer, it can be slowed down without touching a collector. From 31 to 59 seconds, the second reading of a minute would come late in it or not at all. With 60 there are no live readings, and so no averages and highest power within a minute.
- **Load.** With 20 simulated homes at one reading a second, the server used about 0.2 % of one core of a Mac and 20 MB (release build, no pages open, without PostgreSQL). A home causes about 0.6 kB a second, 50 MB a day, not counting TCP and TLS.

## Buffer

- While the server can be reached, hardly anything is written to disk, to spare the SD card: only the confirmed time, at the first connection and then at most once an hour.
- While it cannot be reached, stored readings go to files in `spool/`, up to 7 days, and are sent in order later.
- **A broken disk does not stop the collection.** Files that cannot be read are skipped and left alone. While nothing can be written, readings stay in memory (up to 24 hours and 8 MB, lost when the program ends), and the error is logged again and again.
- If `device.json` cannot be read, it is not overwritten. Reading it is tried again, and the collector returns to that device as soon as it works. Meanwhile, readings are kept with the identification number of the device they are from. They are not sent until it is certain which device is to be used, and those of another one are then deleted.
- Only if the data directory does not exist and cannot be created does the collector refuse to start. Nothing can be lost then, and whoever installs it notices.

## Clock

Many Raspberry Pis have no battery for their clock and start with an old time. Wrong times must not get into the history, but good data must not be thrown away for lack of a proof. `clock.rs` has the details.

- Times are in UTC. A stored reading has the time of the full minute for which it was planned, so that it is recognised when it is sent again.
- At the start, the collector waits as long as the clock is before the date on which the program was built.
- The server compares the clocks at `hello` and refuses more than 60 seconds of difference (`clock_skew`). If it accepts, the clock of the collector is known to be right at that moment. This is kept in `clock.json`.
- Every unsent reading carries an ID of the boot and the difference between the clock and one that never jumps, so it can be judged later.
- **A reading is deleted because of its time only if that is certainly wrong**: if its clock differs by more than 60 seconds from every right one of the same boot. If nothing is known about its boot, only if its time is more than 60 seconds in the future, or more than 60 seconds before a time that had been confirmed when it was taken.
- Any other reading of an unconfirmed boot is sent, with a warning in the log. If it has fallen into the time of a power cut, the energy is still right. Between readings from before the cut, the counters would go up and down and energy would be counted twice, which the comparison with the confirmed time prevents. A wrong time stays unnoticed only in a gap of 2 minutes or more, and only in one of two cases: the gap is within an hour after the last confirmed time and no later unsent reading has a right clock; or the readings after the gap are from an unconfirmed boot too.

## Connection to the server

The collector connects to `wss://<server>/collector/v1` with `Authorization: Bearer <credential>`. The messages are defined and documented in `crates/protocol/src/message.rs`, the limits in `limits.rs`.

| Message | From | Purpose |
|---|---|---|
| `hello` | collector | Version, clock, and the remembered device. Has to arrive within 10 seconds |
| `report` | collector | One or more readings |
| `status` | collector | What has become of the device: found, moved, missing, another one, several. Its time is that at which the collector noticed it, also if it is sent again after `hello`: the server [records](data.md#events) by it since when the device was missing |
| `ack` | server | Everything up to this number is stored; the collector deletes its copies |
| `reject` | server | With a number: this report is refused, and only it is dropped. Without: the connection ends |
| `live` | server | Starts or renews live readings |
| `switch_device` | server | Which device to use: change from `from` to `to`; without `to`, do not use `from` any more; if both are the same, `from` may be used again. There is no answer except the next `status` |

```json
{
  "type": "report",
  "seq": 1024,
  "live": false,
  "samples": [{
    "ts": "2026-12-22T15:14:00Z",
    "raw": {
      "027D01": {"E4": "22", "D3": "FFFFFF14"},
      "027901": {"E0": "0000"},
      "02A501": {"F5": "FFFFFFE10000010B000000007FFFFFFF"}
    }
  }]
}
```

**Numbers and copies**

- `seq` starts at 1 in every connection and is not stored. After reconnecting, everything without an `ack` gets a new number. Live reports have none, because they are never confirmed.
- **Home and time identify a stored reading**, so sending it again does no harm.
- During live readings, the values of the full minute are sent twice: at once as a live report, so that nobody has to wait, and then complete for storing. The live one has the real time and is always newer, so pages never see a value twice, and only it counts for the averages. Without live readings, pages get the stored one.
- A report has at most 120 readings and 1 MiB, and a reading about 32 kB (the real device needs about 1.8 kB). The collector leaves out values that are not required to stay below that. A required value of more than 64 bytes is taken for an error and left out. A reading that does not fit alone is dropped.

**Refusals**

- **`clock_skew` never costs data.** It could be the clock of the server that is wrong, so the connection ends and the collector tries again later. The server uses it, always without a number, when a reading from the future or older than 7 days arrives in a running connection.
- In the first 30 seconds after `hello` the clocks are known to agree, so such a reading is wrong itself. It is refused with a number (`invalid_message` or `sample_too_old`); otherwise it would be sent for ever.
- `device_unknown`: the server does not know from which device stored readings are. The collector keeps them for later.
- `switch_device` is followed only if `from` is the remembered device, so late or repeated ones do no harm, and only after `device.json` could be written; otherwise a restart would undo it. Writing is tried again every minute.
- Unknown messages and fields are ignored on both sides, and `hello` has a protocol version. **Collectors in homes are older than the server, so changes have to stay compatible.**

**Reconnecting**

- If the server cannot be reached, the pauses grow from 1 second to at most 45, each shortened at random by up to half. So all collectors are back within about a minute, spread out: 1,000 of them cause about 30 attempts a second. The server derives from the same constant how long after its start a missing collector is no reason to worry.
- After a refusal or a wrong credential, waiting does not help, so the pauses are much longer (up to 15 and 60 minutes).
- **A credential can have one connection.** A new one replaces the old one, which is closed with code 1008 and the reason `replaced by a newer connection`. A collector that is told so logs that another one is running with its credential, and waits 5 to 10 minutes, and up to an hour if it happens again. The server logs a warning after three replacements in an hour.
- If the database is slow or fails, the server closes the connection with code 1011. Its statements are also limited in PostgreSQL itself (10 seconds for a lock, 13.5 for a statement), because giving up on a statement does not end it, and trouble with one home must not block the others. Rollups and retention have connections of their own with 10 minutes for a statement. Migrations have no limit.

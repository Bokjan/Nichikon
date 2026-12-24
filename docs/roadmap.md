# Roadmap

What is still to be done. As of 2026-12-24.

Done are the reference of the device, collector, server and rollups (stages 0 and 1), login, API and 「現在」 (2a), 「履歴」 (2b), and accounts, homes, sharing, administration and the installable app (3). With the deployment (4), the first version is complete.

## Deployment

- **Server**: a Docker image, an example for compose, instructions for the installation, and an example for a daily backup. The plan is in [architecture.md](architecture.md#deployment).
- **Collector**: the first [release](development.md#release-builds). Until it is published, the commands on the settings page lead nowhere.
- Before that, start `.github/workflows/collector.yml` by hand and try the [installation](collector.md#installation) on a Raspberry Pi, a Mac and Windows. So far it was only tested with a made-up system, and the code for Windows was only compiled. What matters most: does the service find the real device, does it come back after a restart of the computer, and are unsent readings still there after an update?
- **To be decided first**: which reverse proxy is used and, depending on that, how to limit logins for each IP address.

It is done when somebody can install both parts on a new Raspberry Pi and a new server by following the instructions.

Deploying the server earlier without Docker would start the real history sooner. It needs the same decisions and a reverse proxy, because the login needs HTTPS. From the first deployment on, [migrations can only be added](development.md#sql-and-migrations).

## Checks on the real device

The numbers are those of the [open questions](device-protocol.md#12-open-questions), which say how to decide. Those without a number are compared with the vendor's app.

| Check | No. | Matters for |
|---|---|---|
| 「現在」 by day while generating, charging, discharging and selling: values, names, direction of the arrows | – | Flows, totals and curves of today |
| Values while selling, sold energy | 2, 4 | Everything about selling, self-consumption |
| PCS `E0` with an empty battery and while charging from the grid | 6 | Energy used by the house |
| Properties that are not updated in standby | 7 | Flows, energy |
| Energy that can still be charged and discharged, compared with the display | 9 | Remaining time |
| Solar `D1` during restraint | 16 | Marks for restraint |
| Fault code (`89`) during a fault | 17 | Marks for faults, notifications |
| `F5` while a large load such as a kettle is switched on and off. Stop the collector and run `tools/nichicon_el.py watch -i 1`. Is there a single value far above the load, or a negative one, right after switching? | – | [Highest power](data.md#power-within-a-minute) |
| The device while it is read every second for a long time: slow or missing answers, the vendor's app. If there is trouble, make the interval longer in the server | – | Everything |

## Checks after publishing

So far, everything was checked without HTTPS on a computer. This needs the deployment:

| Subject | What to check |
|---|---|
| Cookie | Is the cookie with `Secure` and `__Host-` stored and sent through the proxy? |
| Requests from other sites | Are changes from the own pages accepted with the real host name? If the proxy changes `Host`, old browsers get 403 for every change |
| Stream | Does the proxy hold back events? Does an open page end at once after a logout or the end of sharing? |
| Collector | Does the proxy pass on WebSocket and `Authorization`, and also the 401 for a wrong credential? |
| Logs | Is the log of the proxy free of cookies, `Authorization` and tokens of links? |
| Vendor's app | Do the values of a day, a month and a year without gaps agree with it, within the rounding? This needs real history: a full month, and the total of full months for a year. It is the last open condition of 「履歴」 |

On real phones, which need HTTPS for the installed app:

| Subject | Phone | What to check |
|---|---|---|
| Adding to the home screen | iPhone, Android | Do the instructions fit? They follow iOS 26 (「…」, 「共有」, 「その他」); is 「ウェブアプリとして開く」 on at first? Other browsers than Safari as well. Is the icon complete? |
| Opening from there | iPhone, Android | Is one still logged in? Can the status bar be read in light and dark mode? Does the menu keep clear of the system's bar? |
| Opening in airplane mode | iPhone, Android | Do name and reason appear at once, and does it go on by itself afterwards? |
| Returning after hours | iPhone | Do old values never look like present ones, and do new ones come at once? |
| Updating the server | iPhone, Android | Is a closed app new when it is opened? Does 「現在」 reload after 5 minutes without a touch? Does 「履歴」 only show a notice? |
| Opening an invitation from a messenger | iPhone, Android | Does it open in the browser or the app? Can one join and return in both? |
| 「ライセンス」 | iPhone | Can one return from there? |

## Later

Candidates in this order. None is promised.

### 1. Notifications

- For faults of the device, a collector that is disconnected, and a device that does not answer. Short interruptions are left out, and a recovery is told once. If wanted, a summary of the day before in the morning.
- For whoever allows it on a device. Owners get everything at first, viewers choose.
- With Web Push, which needs HTTPS and, on an iPhone, the installed app. The messages go through the servers of the browser vendors. That is the one exception to using no external service; it needs no contract, and the content is encrypted. An outage of the server itself cannot be told in this way.
- With a list of events: faults, disconnections, changes of the mode, restraint. Most of them can be taken from the rollups for the past as well. Disconnections leave no trace there once the readings have been sent later, so they are recorded only from then on.
- If one reading a minute is too slow for faults, the notifications of the device itself may help (question 8).

### 2. Electricity costs

- Prices by time of day, basic charge and selling price, each with the date from which it applies, so that a new price does not change the past. Also prices that rise with the amount used.
- Costs, income and savings by day and month. The monthly fuel cost adjustment and the renewable energy surcharge are entered by hand, so the result is called an estimate.
- Only hours are kept for ever. Prices that change at half past can only be calculated as long as there are 15-minute values, which is 3 years.

### 3. Analysis and advice

Needs the costs and some months of data.

- What another mode, or charging at cheap times, would have cost.
- A hint if clearly less is generated than usual.
- Capacity and efficiency of the battery over the years.

### 4. Small things, at any time

CSV export, a full-screen view for a tablet on the wall, integration with Home Assistant.

## Not planned

| What | Why |
|---|---|
| Controlling the device | The project only reads. Advice stays advice |
| Native apps | First see whether Web Push is enough |
| V2H, devices of other vendors | Cannot be tested |
| Forecast of the generation | Needs weather data from outside, which would tell somebody roughly where the home is |

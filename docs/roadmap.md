# Roadmap

What is still to be done. As of 2026-12-27.

Done are the reference of the device, collector, server and rollups (stages 0 and 1), login, API and 「現在」 (2a), 「履歴」 (2b), accounts, homes, sharing, administration and the installable app (3), and the [server](deployment.md) with its backup (first part of 4). Since 2026-12-25 the server is in use, with a collector on a Raspberry Pi. The collector is released since 2026-12-27 (v0.1.0).

Added since then are the health of the battery and times without the grid, 「現在」 as a dashboard, comparison with any period, reports of months and years, a choice of pictures for the flows, a menu that can be collapsed, the whole content of the dashboard on a phone, a choice of light or dark, the name 「ひだまり」 with its icon, the page 「お知らせ」 with a record of disconnections, notifications, and the real moon and the weather in 「風景」.

## Installation of the collector

For a release, GitHub installs, updates and removes a real service on Linux, macOS and Windows Server, but with a simulated device whose address is given, and without a server that answers. What that cannot show:

- Try the [installation](collector.md#installation) with the commands of the settings page on a Mac and on Windows at home. Does the service find the real device, also after a restart and after sleep? Does Windows warn of the program, which is not signed?
- On a Raspberry Pi with 64-bit Debian 13, `nichikon-collector install` was run with a program built by hand. The service finds the real device, delivers, and comes back after it was killed. Still open there: a restart of the computer, an update with unsent readings, and `install.sh`, which downloads the program.

It is done when somebody can install both parts on a new Raspberry Pi and a new server by following the instructions. The server with a Caddy of its own (`compose.caddy.yaml`) has not been tried yet, only the one behind a shared proxy.

## Checks on the real device

The numbers are those of the [open questions](device-protocol.md#12-open-questions), which say how to decide. Those without a number are compared with the vendor's app.

| Check | No. | Matters for |
|---|---|---|
| 「現在」 while selling: values, names, direction of the arrows. Generating, charging and discharging were right | – | Flows, totals and curves of today |
| Values while selling, sold energy | 2, 4 | Everything about selling, self-consumption |
| PCS `E0` with an empty battery and while charging from the grid | 6 | Energy used by the house |
| Properties that are not updated in standby | 7 | Flows, energy |
| Energy that can still be charged and discharged, compared with the display | 9 | Remaining time |
| Solar `D1` during restraint | 16 | Marks for restraint |
| Connection to the grid in a power cut | 15 | 「自立運転」 everywhere, also in 「お知らせ」 after the readings were sent later |
| Fault code (`89`) during a fault | 17 | Marks for faults, notifications |
| `F5` while a large load such as a kettle is switched on and off. Stop the collector and run `tools/nichicon_el.py watch -i 1`. Is there a single value far above the load, or a negative one, right after switching? | – | [Highest power](data.md#power-within-a-minute) |
| The device while it is read every second for a long time: slow or missing answers, the vendor's app. The first 24 hours were without trouble, even with two collectors on two computers for a while. If there is any, make the interval longer in the server | – | Everything |

## Checks with the deployed server

The server is reached through HTTPS now, which was not possible during development. Login and changes with the real host name, the connection of a collector, and the log of the proxy (no access log, cookies hidden in errors) have been checked. Still open:

| Subject | What to check |
|---|---|
| Stream | Does the proxy hold back events? Does an open page end at once after a logout or the end of sharing? |
| Vendor's app | Do the values of a day, a month and a year without gaps agree with it, within the rounding? This needs real history: a full month, and the total of full months for a year. It is the last open condition of 「履歴」 |
| Weather | Does the server reach Open-Meteo, and does the log stay free of `no weather from the service`? Does the [guess](data.md#weather) agree with the sky, for some weeks without a postal code? |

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
| Choosing a period to compare with | iPhone, Android | Does the calendar open after the list of the system, and can it be closed? |
| 「現在」 with each picture | Android | Does it move smoothly, and does the phone stay cool? On an iPhone it does |
| 「風景」 while it rains or snows | iPhone, Android, a display on a wall | The same. Does 「天気：Open-Meteo」 open beside the installed app, with a way back? |
| 「現在」 on the first screen | iPhone, Android | Is the card of the battery whole? Does the bar keep clear of the line for going home? Can the line with the notices be read and opened? |
| 「お知らせ」 | iPhone, Android | Can the bell be pressed easily? Does its dot go on all devices once the page was opened on one? |
| Notifications | iPhone, Android, Mac | Does the question come with the press? Does a test arrive, soon and with a sound? Does a press lead to the right page, and what happens to something that was being typed? Do they survive an update of the system, and stop after a logout? On an iPhone, are those closed that are still shown at the logout? |
| Printing a report | iPhone, Android | Is it light and complete? A month should be one page of A4, a year two |

A large display stays awake in the full view. Safari and Firefox on a computer have not been tried with the dashboard, the pictures of the flows and the reports at all.

## Before others use it

- Keep samples of what each released collector sends, receives and stores (unsent readings, `device.json`, `clock.json`), made from its tag, beginning with v0.1.0. Tests read them, and nobody edits them. Today, the tests of the messages are written from the present types, so a renamed field would be "corrected" there too. Not needed as long as all collectors can be updated together with the server.

## Later

Candidates in this order. None is promised.

### 1. Notifications

- Whether the 10 minutes of the [four notifications](data.md#notifications) are right shows only after they have been used on phones for a while.
- If one reading a minute is too slow for faults, the notifications of the device itself may help (question 8).
- An outage of the server itself cannot be told in this way. That needs somebody else who watches it.

### 2. Electricity costs

- Prices by time of day, basic charge and selling price, each with the date from which it applies, so that a new price does not change the past. Also prices that rise with the amount used.
- Costs, income and savings by day and month. The monthly fuel cost adjustment and the renewable energy surcharge are entered by hand, so the result is called an estimate.
- Only hours are kept for ever. Prices that change at half past can only be calculated as long as there are 15-minute values, which is 3 years.

### 3. Analysis and advice

Needs the costs and some months of data.

- What another mode, or charging at cheap times, would have cost.
- A hint if clearly less is generated than usual.
- Efficiency of the battery over the years. Its capacity and health are already in the history.

### 4. Small things, at any time

CSV export, notes on days (such as a new appliance) that appear in the charts, integration with Home Assistant.

## Not planned

| What | Why |
|---|---|
| Controlling the device | The project only reads. Advice stays advice |
| Notifications with a summary of the day before, or that a report is ready | Notifications are for what somebody has to know. Both can be looked up at any time and ask for nothing, and 「現在」 already names new reports in the first 7 days of a month. One every morning could lead people to turn off all of them, also those about faults |
| Native apps | First see whether Web Push is enough |
| V2H, devices of other vendors | Cannot be tested |
| Forecast of the generation | The weather that the server gets is only for the picture on 「現在」, and only for homes with a postal code. A forecast in kWh would also need the direction and slope of the panels, and would be wrong often enough to be blamed for it |

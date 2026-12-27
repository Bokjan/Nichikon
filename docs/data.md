# Data

How raw values become what the pages show. The properties themselves, and how certain their meaning is, are in [device-protocol.md](device-protocol.md). The columns are documented in `migrations/`, the API in `crates/server/openapi.json`.

## Where the values come from

| Value | Source | What is known |
|---|---|---|
| Charge (%) | Battery `E4` | Same as in the vendor's app, checked only at a low charge |
| Battery power | Battery `D3`. **Charging is positive** | Agrees with `F5` and, while charging, with the app. 0 in standby |
| Generated power | Solar `E0` | Same as in the app |
| Grid power, house power | PCS `F5`, first two values. **Selling is positive, buying negative** | Vendor specific. Agrees with the other values. Not checked while selling |
| Bought and sold energy | PCS `F6`, first two values | Vendor specific. Bought energy agrees with the app. Sold energy is not checked |
| Generated energy | Solar `E1` | Agrees with the integral of `E0` and with the app |
| Charged and discharged energy | Battery `A8` and `A9` (AC) | Discharged energy agrees with the integral of `D3`, charged energy is about 5 % larger |
| Output and input of the PCS | PCS `E3` and `E0` (AC) | Only for the energy used by the house. `E3` agrees with measurements. Of `E0` it is only known that it grows |
| Capacity | Battery `A3` (AC) | What a full battery can deliver. Not compared with a display |
| Energy that can still be charged and discharged | Battery `A4` and `A5` (AC) | Not compared with a display. `A5` = 0 means empty |
| Operation mode | Battery `F0` | Vendor specific. Green mode, selling mode and manual charging are confirmed; anything else is an unknown mode |
| Times of the mode | Battery `F8` | Vendor specific, confirmed for both automatic modes |
| Output restraint | Solar `D1` | Not observed during restraint |
| Fault, fault code | `88` and `89` of battery, solar and PCS | Only observed without a fault. `88` decides whether there is one. The code is the first `89` other than 0 in this order, and is only read once a minute. The vendor's code `86` stays in the raw values |
| Health of the battery | Battery `E5` | Calculated by the device, in whole percent. Values above 100 count as missing. Not compared with a display |
| Connection to the grid | PCS `D0` | `00` and `02` are connected, `01` is without the grid, anything else is missing. [Not observed in a power cut](device-protocol.md#12-open-questions). The same property of the solar object, and `DB` of the battery, stay in the raw values |
| For comparison only | Battery `D8`, `D6`, PCS `E7`, solar `E3` | Stored, but not used for anything |

- Power is in W and energy in Wh, both as whole numbers. Counters are cumulative.
- **Missing is `null`, never 0.** Which codes mean "no data" is in [the device reference](device-protocol.md#10-values-that-mean-no-data).
- **Only instance `01` of each class is used**, and the server logs a warning about others. If another object took the place of one that did not answer, its counter would look like a huge amount of energy.
- The identification and serial numbers are never stored with readings. If they are in the raw values nevertheless, the server removes them.

## Energy

**Energy is the difference between counters, never the integral of power.** So readings that are missing do not change a total. The device has no counter for what the house uses, so this is calculated on the AC side of the PCS:

> used = bought − sold + PCS output (`E3`) − PCS input (`E0`)

- Losses between the PCS, the battery and the panels do not matter here, and the four counters come in one answer, so they are from the same moment. "generated + bought + discharged − sold − charged" is not used, because [measurements](device-protocol.md#93-generating-and-charging-by-day) showed about 5 % of the charged energy missing in it.
- It is calculated from steps between readings that have all four counters, never from four finished amounts, which could cover different times.
- The four counters are rounded separately, so the result can be off by a few Wh or slightly negative. The API returns it as it is, so that sums stay right, and only the pages show 0 instead.
- For charged and discharged energy, the AC counters `A8` and `A9` are shown. Both seem to be converted from the DC side with a fixed efficiency (inferred), so an efficiency calculated from them only shows changes over time and must not be compared with other devices or a data sheet.

**Steps.** Energy is added up from the steps between one reading and the next. The difference between the last values of two buckets would lose everything before a reset within them. A step belongs to the bucket in which it ends, with the end included. So the energy of a day is the difference between the counters at its two midnights.

| What happens | What is done |
|---|---|
| A counter goes down | It was reset. Counting goes on from 0, and `resets` is marked. For the energy used by the house, the whole step is left out if one of its four counters was reset or made an impossible step |
| A step is larger than 30 kW × time + 5 kWh | Impossible. The step is left out and `implausible` is marked. The next one starts from the new value |
| A single reading does not fit between those before and after it, which fit each other and are at most 15 minutes apart | The reading is wrong and left out. Until the next reading has arrived, it is treated as a reset or an impossible step. Then the energy is calculated again. Two wrong ones in a row look like a reset |
| Readings are missing | The energy of the whole gap is in the bucket in which readings start again, whose `gap_from` says since when. How it was spread over the gap is not known, so it is never divided up |
| The device was replaced | The step from the old to the new device is not counted. The bucket with the first reading of the new one has `device_replaced`. What flowed in between is in no bucket. If the same device is registered again, counting just goes on |

- **Late readings around a replacement**: everything up to the last reading that was stored before the new device was registered is from the old one. After that, until the registration, readings do not tell which device they are from, so a gap of 10 minutes or more counts as the replacement.
- `energy_until` is the last moment up to which the energy is in the bucket. If a single counter was missing for some time, only the bucket in which it stopped shows that. Pages take a difference of up to 3 minutes for normal, because the newest reading is always a little old.
- Some devices are said not to update everything in standby. Whether this one does is [open](device-protocol.md#12-open-questions).

## Power within a minute

Readings of every second are not stored. The server collects them in memory, and 3 seconds after the end of a minute it calculates the average, lowest and highest power of generation, house, grid and battery (`crates/server/src/minutes.rs`). Lowest and highest have a sign too.

- The minute at `T` consists of the readings from `T` up to, but not including, `T` + 60 s, and is added to the stored reading of `T`. That one is stored at once and not only after the minute; otherwise a crash would lose it.
- **At least half of the minute has to be known**, for each power separately. A reading speaks for the time until the next one, but not for longer than 5 seconds or the interval, whichever is longer. Every second has the same weight, even if two collectors were running for a part of the minute.
- **Without an average, the power at the full minute takes its place**, and that of the lowest and highest as well. This is the case for readings sent later, after a crash, and with an interval of 60 seconds. It is the same in every query and rollup.
- Times are those of the clock of the server. If the clock of the collector is wrong, the stored value beside an average is from up to a minute earlier or later.
- A minute is kept for 5 minutes for whatever arrives late, and written again if there is more.
- **The highest value is not corrected.** House and grid power are in one property and so from the same moment. No order of reading can invent a peak, and leaving out the highest value would remove real loads of a second or two. Whether the device itself is wrong for a moment is [still to be checked](roadmap.md#checks-on-the-real-device). Generation and battery come in other answers, so the four powers do not always add up while something changes.

## Tiers

| Tier | Content | Kept | Used for |
|---|---|---|---|
| Newest | Everything of the newest stored reading | Until the next one | The present, after a restart of the server |
| Raw values | What was received, also properties that the server does not know. About 80 MB for a home in 30 days | 30 days | Decoding again after a correction, new values |
| 1 minute | Everything at the full minute, and average, lowest and highest power. About 130,000 rows and 35 MB for a home in 90 days | 90 days | Curves of a day |
| 15 minutes | Power, energy, charge, mode, marks | 3 years | Curves of a week, days older than 90 days |
| 1 hour, 1 day | Energy, charge and marks. Both have the last health of the battery and the number of readings without the grid. Hours also have the last charge (in percent and as energy) and mode, and the highest power | For ever | Months, years, everything, heat map |

The times can be set (`--retention-1m-days` and so on). `migrations/0003_rollups.sql` explains every column of the rollups, but for those added in `0005_dischargeable_last.sql` and `0006_health_and_grid.sql`.

- **Whatever the history shows has to be in the hourly data**, because the finer tiers are deleted. So hours keep the number of readings with a fault, with restraint and with an empty battery, the last fault code, the last charge, the energy that was left then, and the last mode. Days do not repeat what the hours can tell, except for the health, because years are made of days.
- **A reading that does not say whether there is a grid is not counted** as one without it. So these numbers can show that a home ran without the grid, but never that it did not.
- **Rollups** are calculated by a job that runs every 5 seconds. Whatever stores or changes a reading marks the 15-minute bucket, and the job goes on to the hour and the day. So late readings take the same way as new ones.
- **Deleting** is dropping whole months (in UTC), so data stays up to a month longer. A month is not dropped as long as a rollup that needs it is missing. The last counters before it are kept in `energy_baselines`, so that the energy of a collector that was away for months is not lost.
- Collectors can send readings of the last 7 days. This is much less than the 90 days of the minutes, so what is needed for calculating again is always there.
- **Days and hours are those of the time zone of the home.** A day can have 23 or 25 hours. The time zone cannot be changed later, because the old rollups were cut by it and the finer data is gone.

## What the API makes of it

- **The server chooses the tier**: for `power`, minutes up to 2 days and 15 minutes up to 31 days. If data at the start of the period has been deleted, it takes the next coarser tier. An answer never mixes tiers, so old days are coarser, but never empty. `periods` uses the finer tiers for longer times, because its answers are short, and `summary` uses hours and days.
- Whether data has been deleted is found out by looking at the oldest partition and whether there are hourly data before it. The settings cannot tell: months stay longer, and raising a limit does not bring data back.
- **Hourly data has no average power.** It is the energy divided by the time in which it flowed, which is estimated from the number of readings and `gap_from`. If more than 3 minutes are missing or added, there is no value, because it would be the power of another time. The remaining error is about 5 %.
- **3 minutes** is the general limit for what does not count as missing: about as long as a restart of the collector or a short interruption takes. It is `TOLERANCE` in `crates/server/src/api/tier.rs`, and the pages use the same value.
- **`gap_from` is `null` for every ordinary bucket**, so in the first one with data it does not mean that there was nothing before. Where a home begins is told by `extent`.
- `periods` lists times of restraint, faults, without the grid, modes and missing readings. In the coarser tiers, one reading with a fault, with restraint or without the grid marks the whole step, so that short faults do not vanish with age. A step counts as missing if it has less than half of its readings. If only empty steps counted, a long gap across two steps would not be seen. If every missing reading counted, a home with a bad connection would always have a gap. An hourly step can hide a gap of exactly 60 minutes. At most the newest 500 of each kind are returned, counted for each kind, so that frequent restraint does not hide a rare fault.
- `expected_samples` starts with the first reading of a home; otherwise the day, month and year of the start would seem incomplete for ever.
- **Highest power** is taken from the hours, so it stays the same when finer data is deleted. Only its time gets coarser.
- **Formulas exist only once.** Self-sufficiency and self-consumption are calculated only in the web app (`web/src/energy/shares.ts`), because it needs them for parts of periods as well. The efficiency of the battery and whether a period is incomplete are calculated only by the server, which knows about replaced devices and the charge before the period.
- Long answers of `power`, `energy`, `summary`, `periods` and `events` are compressed. A year by hours is 3.3 MB, compressed about 180 kB. Attacks on compression such as BREACH do not apply, since these answers contain no secret beside something that an attacker can choose. Other answers, which contain names, are not compressed, and the stream is not because events would be held back.
- With five homes and ten years of data, answers take up to 50 ms on a Mac, and up to 0.2 s for a long period that was not read before.

### The present

- **The newest live reading comes from memory**; otherwise a page that was just opened would show a value up to a minute old.
- **The server calculates the age of a value** (`age_s`), corrected by the clock difference from `hello`, and the page adds the time since then. So wrong clocks of collectors and browsers do not matter. An older reading never replaces a newer one, by the same corrected time.
- **`connection`** is `connecting` for 10 seconds after a connection was lost, and for 60 seconds after the server was started if the collector had been connected before. Otherwise, every restart of the server would tell people to check their internet connection. 60 seconds is the [longest pause of a collector](collector.md#connection-to-the-server) and some time to connect.
- **Health and connection to the grid** are asked for once a minute, so they belong to the state and not to the live readings. They are those of the newest stored reading, and `null` as soon as it is 3 minutes old.
- The stream is registered before the present state is read. In the other order, a change in between would be lost.

## Events

「お知らせ」 lists what has happened in a home: faults, times without the grid, times without a collector, and times in which the device did not answer. Modes and restraint are part of ordinary operation and only in the history.

**Faults and times without the grid** come from the readings, by the same code as `periods`. So those that are sent later change what is said about them.

**Disconnections and a missing device are recorded** (`site_events`) while they happen, because the readings hide them once they have been sent later. Nothing is known about the time before the migration `0007`, or before the home was added, and `recorded_since` says so.

- A job looks at all homes every 5 seconds (`crates/server/src/events.rs`), by the same rule as the notices of the pages (`judge` in `web/src/present/condition.ts`). Only what has lasted for 3 minutes is written, with its real start.
- A disconnection begins when the connection was lost, which is noticed up to a minute late after a power cut, and ends up to 5 seconds late.
- A missing device begins and ends at the time that the collector gives, so it also goes on and ends while the collector is away. That clock can be wrong, so it never begins before the newest reading, and never ends before the server has last heard that the device was missing. After a restart, only the start limits this. It also ends when the device is released.
- **A time in which the server knew nothing is not blamed on a home**: a stop, a crash, or a failure of the database of more than a minute. Collectors have a minute to come back afterwards. For one that does, an event that was going on ends at the last moment of which the server knew something (`event_recording`), which does not move on before that minute is over, or several stops in a row would count as known. One that does not come back counts as offline since the start of the server. So a real disconnection within such a time can be missing.
- If only the way to the server fails, for example the reverse proxy, every home has a disconnection. That is what it was, but not the fault of the homes. And two servers with one database would write and end the same event again and again.

**How an event ended**: `ended` only if a reading or the collector has said so, `ongoing` only if something from the last 3 minutes says so. Everything else is `unknown`:

- The readings stop. More than 3 minutes without any also make two events of one, as in `periods`.
- A fault gets another code. The device shows only the first one, which can hide the other.
- The device was missing and the collector is away.
- The end lies in data of 15 minutes or an hour, which cannot tell a reading that says that it was over from one that says nothing.

**Two lists**: everything that was still the case within the last 31 days, by the minute, and what ended before, as coarse as `periods` is for so long a time. What crosses the boundary is only in the first one.

**New to a user**: each member of a home has two marks (`site_members`), for what is recorded and for the readings. The second one is the time of a reading and not of the clock, because a time without the grid is often sent hours later. An event is new if it began, or was recorded, after the mark, so it is not new again when it ends. Marks only go forward, and somebody who joins begins at that moment. If the page is opened during the seconds in which a collector sends its backlog, what comes last can be in the list without being new.

## Notifications

What is told is decided from the same facts as the [events](#events), but more carefully, because a message cannot be taken back (`crates/server/src/notifier/`).

| | The start is told | The end is told, after 10 minutes without a break |
|---|---|---|
| Fault | after two readings in a row with it | all readings say that there is none, the newest one is present |
| Without the grid | after one reading | the same |
| Collector offline | after 10 minutes | a collector has been connected |
| Device does not answer | after 10 minutes, by a collector that is connected | the device has been found, the same one as before |

- **Only readings of the last 3 minutes count**, so what a collector sends later causes nothing. The 10 minutes are counted only up to when the server knew how the homes were, so its own stop is not told as a disconnection.
- A fault is told within about two and a half minutes, a time without the grid within about one and a half.
- **The end waits, and not the next start.** What comes back within the 10 minutes was never over. Otherwise, a phone could say that something is over while it goes on. The text has the time at which it was first seen to be over. A collector that drops out every few minutes therefore never has an end.
- **An end is told only if it was seen**, and only to those who were told of the start: not for a device that was replaced or released, or a collector that was revoked. Who registers in the middle of something hears of neither.
- A fault that changes its code is not told again.
- **A home without a device is not told that it does not answer**, although that is recorded.
- **Every text has a day and a time**, and speaks of a change and not of how it is, because it can arrive a day later. After that, it is given up. It gives no cause, since the device does not say why it runs without the grid, and no advice.

What was decided is stored in one transaction with a message for each browser (`told_events`, `push_messages`). So a restart neither forgets nor repeats it. After a crash or a lost answer, a message can be sent twice, and the second one takes the place of the first on the screen. A message that was certainly never sent does not count as told. A push service that fails is tried again for an hour, with growing pauses of up to 10 minutes.

If the internet of the server itself fails, every home seems offline. A start that has not been sent by then is held back while a collector is there, but one can still go out in the seconds before a collector has come back.

Owners have all four on at first, viewers none. The choice is for each member and home, and counts on all their devices.

## Weather

For the picture on 「現在」, and stored nowhere (`crates/server/src/weather/`).

**With a postal code**, it is what [Open-Meteo](https://open-meteo.com/) says about the cell of 0.05° in which that is ([how it is asked](architecture.md#decisions)). It has the values of the model MSM of the Japan Meteorological Agency, calculated anew every 3 hours and given for every 15 minutes. So this is a forecast for the present and no measurement: a shower can be somewhere else.

- Amounts are converted to an hour. Less than 0.1 mm counts as nothing. The strength goes by the words of the agency: light rain is below 3 mm and heavy rain from 20 mm on (「弱い雨」, 「強い雨」), light snow below 1 cm and heavy snow from 3 cm on.
- If at least half of the water falls as snow, it is snow. Fog and thunder are not known.
- An answer for a time more than an hour away does not count.

**Without a postal code, or if there is no answer**, the clouds are guessed from the generated power:

> part = average of the last 10 minutes ÷ average of the 20 minutes around the same time on the second-best of the last 21 days

| Part | Sky | Clouds |
|---|---|---|
| from 0.7 on | clear | 10 % |
| from 0.35 on | cloudy | 60 % |
| from 0.02 on | overcast | 95 % |

- To change the sky, a limit has to be crossed by 0.05 more than that, for an hour after the guess before.
- The second-best day, because the sun between clouds can give more than a clear sky. A day needs 10 usable readings, and there have to be 5 days.
- **So two of the 21 days have to have been sunny at that time of the day.** If only every fifth day is, that fails in about 6 % of all cases, and if only every tenth is, in about 36 %: in the rainy season, or in winter at the Sea of Japan. Then a grey sky is compared with another grey one and is called clear or cloudy. Nothing notices that.
- **No guess is better than a wrong one.** There is none with fewer than 5 readings in the last 10 minutes, if the newest is older than 3 minutes, or if a single one of them has a reason other than clouds for little power: restraint, a fault, no grid, or a battery from 95 % on while less than 50 W are sold, because the panels then only give what the house uses. If the charge is not known, it counts as full. Such readings of the days before are left out.
- There is also none **where the sunny days themselves are steep**: if the second-best day has less than 0.8 of that power half an hour earlier or later. Sunrise and sunset move by up to half an hour in three weeks, so a clear sky in autumn would be called cloudy or even overcast, in the afternoon with a roof to the west and in the morning with one to the east. Nor if it has less than a quarter of the highest 15 minutes of the 21 days, because the sun is low then. What is left around noon is about 8 hours a day in June and 5 in December for a roof to the south, and 7 to 8 and about 4 for one to the west or east.
- Nor is there one below 0.02: snow on the panels, or they are switched off.
- Rain and snow cannot be guessed and are `null`.

All of these numbers are first guesses. With 60 days of made-up history from autumn, there were guesses from 9:30 to 15:00, and clear, cloudy and overcast were about as frequent as such days are in it, at all these hours. With a calculated sky without clouds over Tokyo and Sapporo, and roofs to the south, southwest, west and east, no time of the year was called cloudy. The real sky, haze and shadows on the panels have not been compared.

## Estimates and derived values

Totals and main charts only show what follows directly from measurements and counters. Everything that needs an assumption is under 「詳しく」, and is 「－」 if the assumption does not hold. Shares are calculated from the totals of a period, never as an average of days.

| Value | Calculation | Limits |
|---|---|---|
| Self-sufficiency (「自給率」) | (used − bought) ÷ used. Never below 0 %. None if nothing was used | Too low for a time in which bought energy was charged, too high when that is used. Matters less for longer periods |
| Self-consumption (「自家消費率」) | (generated − sold) ÷ generated. None if nothing was generated, or if more was sold than generated | Assumes that only generated energy is sold. The battery declares that it cannot feed into the grid |
| Used directly (「直接使った分」) | generated − sold − charged | Assumes that only generated energy is charged: too low if the battery is also charged from the grid, and by what the counter for charging has too much (about 5 %). Includes losses. None if charged + sold is more than generated |
| Time with an empty battery | Readings with `A5` = 0, a minute each | Too short if readings are missing |
| Efficiency of the battery | (discharged + increase of the charge) ÷ charged. The increase is the difference in percent × capacity, from the last charge before the period | Only if at least 5 times the capacity was charged; otherwise rounding would matter too much. None after a reset, an impossible value or a replaced device |
| Capacity | Highest `A3` of the period | Calculated by the device, not measured |
| Full charges (「満充電の約19回分」) | discharged ÷ capacity | How many full batteries the discharged energy is, not how often the battery was full |
| Average day | Average for each hour of the day | Only hours whose energy is completely known, and at least 5 days |
| Best days and months of a report | The highest value as it is shown, so several can share it | Only days and months whose energy is completely known, and at least 5 days or 3 months |
| Time until empty or full (「約4時間で空」) | `A5` or `A4` ÷ average power of the last 15 minutes | None below 100 W, if the standard deviation is more than half of the average, or with fewer than 10 readings. Up to 24 hours for empty, but only 3 for full, because charging ends with the sun |
| Incomplete period (「一部欠測」) | Fewer than 95 % of the expected readings | Concerns charge, highest power and time with an empty battery, not energy |

There is no efficiency of the solar panels, such as (used directly + charged + sold) ÷ generated. The generated energy of the device (`E1`) is already the output of the PCS plus what was charged ([measured](device-protocol.md#74-solar-027901)), so the losses of the panels are not in it. With the counter for charging about 5 % too high, the result was 101.4 % on a sunny day (from 9:35 on) and 88.8 % on a cloudy one in December 2026.

The numbers 5 times, 5 days, 3 months, 95 % and those for the remaining time are first guesses, to be adjusted with experience.

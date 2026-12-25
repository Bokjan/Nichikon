# User interface

The web app is in Japanese only. Its everyday screens are 「現在」 (the present) and 「履歴」 (the history); everything else is under 「設定」, 「アカウント」 and 「サーバーの管理」. This document has the rules that hold across screens and the reasons behind them. How a screen looks is best seen by [running it](development.md#running-everything). What the values mean is in [data.md](data.md).

## Principles

- **An old value must never look like a present one.** See the next section.
- **A missing value is not made up.** A line has a gap where nothing was measured, a missing amount is 「－」, and an amount that is only partly right has a mark and an explanation.
- **One colour stands for one thing on every screen**: orange for solar, blue for the grid and what is bought, green for the battery and what is charged, purple for the house. What is sold (pink) and discharged (yellow-green) differs from its opposite in totals, tables, bubbles and charts, and in the picture of the flows. A name is always beside it, and everything else, such as buttons, marks and differences, is neutral. The colours are in `web/src/styles/tokens.css`, with a contrast of at least 3:1 and tested for colour blindness; check both light and dark after a change. The vendor's app uses the same colour for different things, which is hard to read.
- **Units never change**: power in kW with two decimals, energy in kWh with one. A value that jumps between W and kW is misread.
- **The same thing has the same name everywhere** ([glossary](#glossary)).
- **Nothing moves while somebody reads or touches it.** The place for a value is there before the value, and a number may change its length without moving anything else.
- **Phone and computer have the same functions**, only laid out differently.
- **Somebody who knows the vendor's app should find their way**: the same cross-shaped picture of the flows, the same names of the modes, and everything from its history above 「詳しく」.

## Old and missing values

「リアルタイム」 is shown only if the collector is connected, the device is found and the value is at most 10 seconds old. If one of the following is true, a band says why and when the last reading was, and the values turn pale, the lines stop, and the remaining time is hidden. Only the first one is shown, because nothing is known about what is behind it, and because a problem with the server must not be taken for a fault at home:

1. The browser cannot reach the server, for 10 seconds or more.
2. The collector is not connected.
3. The device does not answer, or another one or several were found.
4. The last reading is more than 3 minutes old, for an unknown reason. There should be one every minute.

- **No false alarm.** After opening a page, returning to it, or a recovery, 2.5 seconds pass before anything is judged, since the first value usually comes in this time. While the server expects the collector back (`connecting`), there is only 「コレクターの接続待ち」 without a band, because the user can do nothing.
- Old values stay visible with their time. A fault of the device that is known only from an old reading is told in the past tense.
- Totals and curves are fetched separately from the live values, so they show their own time (「15:20 時点」) if they have not been updated for 3 minutes.
- **Notes that are needed to read a value right** are short and directly below it. Several are folded into one line that says how many there are; otherwise they would push the charts off a phone. The mark at the heading and this line are always visible.
- What is never folded: problems, that there is no reading yet, what a button is going to do, and who will see what.

## The present

- The picture has the house in the middle, and solar, grid and battery around it. It shows only measured values, so nothing has to be estimated, such as how much solar power goes into the battery.
- 「リアルタイム」 has a dot that fades in and out every 2 seconds, to show that the values are alive.
- 「今日の推移」 is shorter than the day in the history: it has no chart for the power of the battery, because the charge already shows it, but the bubble has all values.
- The direction of a flow is shown with arrows, a slow movement and the name (「買電」 or 「売電」, 「充電」 or 「放電」), its size with the width of the line, up to 6 kW. What is shown as 0.00 kW is a thin grey line. If a value is not known, there is no line, because a thin one means that nothing flows.
- 「充電中」, 「放電中」 and 「待機中」 follow the measured power, not the state that the device reports, which changes later and would contradict the picture.
- The charge in percent is that of the device (`E4`), as in the vendor's app. The energy beside it is what can really be used (`A5` of `A3`), not the rated capacity, which can never be used completely. The two can differ by a few points.
- The remaining time is shown only if it fits the present state, since it is calculated from the last 15 minutes. The times of the mode are shown only if they are those of the present mode: during manual charging, the device still gives those of the last automatic one.
- Which day is 「今日」 follows from the clock of the server and the time zone of the home, never from the clock of the browser. At midnight an open page changes to the new day, even without a connection.

## The history

- **The address contains the period**, so that a reload and the back button work: `/sites/1/history/day/2026-12-24`, also with `week`, `month`, `year` and `all`. The selected day stays the same when the kind of period changes. Without a date it is the period that contains today, also after midnight. `?compare=previous` or `?compare=year` selects a comparison. Weeks start on Monday.
- One can go up to today, not only up to the last reading, to see that there is nothing.
- **No values of one period below the date of another.** When the period changes, the old picture stays complete for up to 0.2 seconds. If the new data takes longer, the date changes and the numbers become 「－」.
- A part that cannot be loaded says so and is tried again, and the others are shown.
- A period that has ended is fetched again for 8 days after its end, because collectors send up to 7 days late.

### Charts

- Quantities with different units never share a chart with two axes. Charts below each other share the time axis. Opposites, such as sold and bought, are above and below the same zero line, without a minus sign and each in its own colour. A line along 0 has that of the grid or the battery, or that of the only direction that is shown.
- Averages of 15 minutes and of hours are drawn as steps. A slanted line would show changes that were not measured. The charge is drawn at the end of its step, because it is the last value.
- **Highest values**: the line is the average. For minutes, the highest value is added if it is at least 200 W and 10 % above the average; otherwise a kettle would seem small. For longer steps it is nearly always higher, so only the summary for screen readers has it.
- **The charge** has its energy (`A5`) beside the percentage in the bubble, as measured and not calculated from the percentage. Beside another period there is no room for it.
- **Bars** have a place for days that are still to come. A day without a reading is hatched, since a missing bar would look like 0. Days before the first reading are not missing and stay empty.
- **A bar after a gap is cut** if it contains the energy of the gap and is more than 1.5 times the scale of the normal bars, and has its value written beside it. Otherwise, one bar would make all others tiny. The energy is not divided among the days, because nobody knows when it flowed.
- The charge is not shown for months and years: nearly every day goes from empty to full.
- **Reading a value** works with the mouse, a finger, and the keyboard, for all charts of a period at once. A finger that just taps should not leave the page, so the bubble stays and has a link to the day. Moving up and down always scrolls the page. The bubble has the same width at all places of a chart, so that it does not jump: `roomFor` finds the widest texts.
- **Power or energy**: a day and a week begin with the curves of the power, and can show bars of the energy for each hour or day instead. The choice stays for other periods until the history is left. Longer periods have only the bars. An hour has no screen of its own, so nothing about its bar may promise one.
- **The keys of a legend are switches** if there are several. What is off keeps its place there with an empty mark and a line through its name, and the scale fits what is left. The last one stays on. A direction that is off is cut off at 0, since drawing it as 0 would be a value. The bubble and the summary keep all values. The choice belongs to its chart, stays for other dates and is not stored.
- The keys lie above the slider, not in it, and fingers have more room than one sees. That reaches into the edge of the charts, but not into the keys beside them. A key behind a bubble cannot be pressed: there, a finger means the charts.
- **Zoom** (days and weeks): drag with the mouse, two fingers on a phone or trackpad, or `+`, `-` and `0`. Totals and table stay those of the whole period. New values never move the visible part. While a finger moves, the vertical axis stays as it is. The shortest range is 15 minutes, or 6 values. Within a week, a range that lies within two calendar days loads the minutes.
- Zoom, bubbles and the heat map are not those of ECharts. One bubble has to serve several charts, work with the keyboard, and let the page scroll, and the Content-Security-Policy forbids the default one. The heat map would need thousands of objects. Charts are drawn on a canvas, so they have to be drawn again when the colour scheme changes.
- The chart code is loaded only when it is needed, since it is larger than the rest of the app.

### Marks and tables

- Restraint, faults, missing readings and other modes are marked behind and below the charts in neutral shades and patterns, never in one of these colours. Green mode is normal and not marked. In 「全期間」 there are no marks, since nearly every year would have one.
- The length of restraint and faults always comes from the number of readings in `energy`. Times from `periods` can include minutes without readings, and two sources would show two lengths.
- A fault code is shown as a number, because its meaning is not public.
- Rows with incomplete energy have a numbered mark with an explanation below. The table replaces the charts for screen readers, so rows and columns have headers. There is no row with a total: it is above, and could differ by a minute.
- With a mouse, the row below it is highlighted, up to a little beyond its text.
- What a mark means for the energy is explained once, with the totals. Tables and bubbles only name the fact.

### Comparison

- A year ago means 52 weeks ago for a week, so that the days of the week match. The dates of the other period are always shown.
- **A period that is not over is compared with the same part of the other one**: today up to the last full hour, the others up to yesterday.
- Compared values are always sums of `energy`, by hours for a day and by days otherwise. Finished amounts would not say where something is missing.
- The difference is that of the numbers shown, so that it can be checked. It is not coloured as good or bad: for sold and bought it would be the opposite, and for the house neither. A percentage is only added if the other value is at least 1 kWh, both lengths are the same within 1 %, and it is at most 200 %.
- **If the energy of one side is incomplete, there is no difference** (「－※」), and a note with the same sign says why. This concerns a gap at the start or end, the first reading of the home within the period, a replaced device, and a reset during a gap, if more than 1 % of the period and more than 3 minutes are affected. A gap in the middle does not matter. If a single quantity is missing, only that one has no difference.
- **Hours are compared by the clock**, not by their order. Where the clocks change, one has nothing beside it, and the bubble says so. Counted from midnight, all later ones would be beside a wrong hour.
- The other period is paler and wider behind the present one, with an outline or a dashed line of enough contrast.

### 「詳しく」

- Heat map and average day are only for months and years. Below that the main charts show more, and for everything there are too many hours. They are loaded when they come into view, or when they are opened on a phone.
- **Only hours that are completely known get a colour.** Others are grey and hatched, and future ones empty. `knownHours.ts` decides this for both parts.
- The shades are steps, so that they can be compared with the legend. Their range covers 99 % of the values, so that charging a car once does not make everything else look the same.
- **No sentence says more than the data can support**: the busiest hour of the average day is named only if all 24 hours have 5 days, and equal numbers count as equal.
- Shares add up to 100 %, and a small amount is 「1 % 未満」, not 0 %. The axis of the capacity starts at 0, so that a small loss does not look dramatic.
- A public holiday counts as a weekday, because the app has no calendar of them.
- The parts of the used energy are only those that follow from counters. Those of the generated energy have one estimate, 「直接使った分」, with a note that says what it assumes. If it cannot be right, the parts at home are 「－」 and their place in the bar is hatched, while 「売電」 and 「自家消費率」 stay.

## Settings, account and administration

- An overview has a row for each subject with its present value, and leads to a detail with its own address. A detail has a link back to its overview, because an installed app has no back button.
- The account is the last row at the side of a PC, and the round button with the first letter at the top of a phone. Logging out, the licences and, for administrators, the way to 「サーバーの管理」 are on its screen. What can appear later than the rest comes last there; if the list of homes cannot be loaded, the message has its own button to log out.
- One filled button is for the main action of a screen or a question.
- What cannot be undone is confirmed with an explanation of what is going to happen. The focus is on the title, not on the button.
- **A credential or link that was issued** is only in the memory of the page that issued it, and gone when the page is left. If it is revoked or used, the page says so and does not show it any more.
- **If an answer did not arrive**, the page says that the outcome is not known, and how to find out. Sending again could create a second home that cannot be deleted.
- **Adding a home**: the steps follow from the state on the server, not from what the page remembers, so they can be continued later or on another device. The time zone is always Japan, where the device is sold. The first device is registered without a question, so the last step asks whether it is the right one. See [collector.md](collector.md#which-device-belongs-to-a-home).
- A new password is typed twice, because only an administrator can help after a typing error. The rule is visible before typing, pasting is allowed, and nothing is cut off. The fields are marked for password managers, and spelling is not checked, because that can send the text elsewhere.
- Pages of links for invitations and passwords have no menu, and work whoever is logged in. They say first who invites to what.
- If sharing ends while somebody is watching, that is explained and not treated as an error.

## Sizes and accessibility

- The layout for computers starts at 60 em (960 px with the usual text), so large text gets the layout of phones earlier. The smallest width is 320 px. Numbers are never cut off.
- On phones the page itself cannot be zoomed, by the user's decision, since it is used like an installed app. Sizes follow the text size of the browser, but an iPhone does not pass on that of its system. Two fingers still zoom the charts. Safari only respects `touch-action` for this, and text fields need at least 16 px, or iOS zooms in on them.
- What can be touched is at least 44 px high.
- Everything also works with the keyboard and a screen reader: charts are sliders with a summary, and a new period is announced. Values that change all the time are not read out, and a band is read out once.
- Colour is never the only sign. With high contrast of the system (`forced-colors`), surfaces get borders, and the colours of data stay.
- Movement stops if the system asks for less of it. Dark mode follows the system.
- A control that has reached its end is `aria-disabled`, not `disabled`; otherwise it would lose the focus. If something with the focus disappears, the focus goes to what took its place.
- **A number and its unit stay on one line.** Use `withUnit` and `tight` of `web/src/format.ts`, or `&nbsp;`; `text.test.ts` finds what was forgotten. Safari even breaks lines within 「12月」.
- Colours, sizes, radii and distances are only in `tokens.css`, and shared parts in `web/src/ui/`. Style sheets of a screen only place them. Areas and distances separate things, not outlines. Tiles with totals have a padding of `12px 14px` at every width.
- What fills a row or goes around it (hover, pressed, focus) has the shape of the row: square, with the radius of the card only at the first and the last one.
- A list to choose from is our own with a mouse (`ui/ListBox.tsx`), because that of macOS is not aligned with its control, and that of the system on a phone. The same goes for choosing a day or a week (`history/Calendar.tsx`).
- Escape and a press beside it close only what is on top: a list first, then the dialog that it is in.
- **The ranges of container queries for one property must not overlap.** Otherwise, the order of the rules decides, and a rule for narrow places can win in a wide one.

## Connection to the server

- **Only 「現在」 uses the stream, and only while it is visible.** A hidden page would use the battery of a phone every second.
- The app reconnects by itself, not `EventSource`, which gives up after an error. Pauses grow from 1 to 30 seconds, shortened at random. If nothing arrives for 35 seconds (two pings), the connection is dead, and events that still arrive are ignored: after a sleep, a device can deliver old ones.
- `EventSource` does not say why it was refused, so `current` is asked. A 401 leads to the login and a 404 to 「住まいが見つかりません」.
- The age of a value grows by the larger of `performance.now()` and the clock, because the first stops while a device sleeps and the second can be changed.
- `online` of the browser only leads to another attempt, and `offline` is ignored. Both are often wrong.
- Totals and curves are fetched 15 seconds after each full minute. The averages of the minute are ready then (a test of the server checks this).

## Installed app, offline and updates

- The app can be installed (PWA). Service workers need HTTPS or `localhost`; without them, everything else works.
- **Only the program is stored, never data.** No answer of the API and no address is kept, so nothing is left for the next user after a logout. Without a connection there is only the name and the reason, not even an old value or the menu.
- **The page of the server comes first**, and the stored one only if there is no answer within 3 seconds or an error of 400 or more. Otherwise, an old page would use a new API after every update. 401 and 403 are shown, since they may be the login of a reverse proxy.
- The service worker (`web/src/worker/`) checks version and content of every file before it stores them, and keeps the files of one former version for tabs that are still open.
- **If the service worker is broken**, start the server with `--no-service-worker`. Browsers then remove it by themselves.

**Updates.** Every answer of the API says which version of the pages the server has. If it differs:

- 「現在」 reloads by itself after 5 minutes without input, since it may hang on a wall.
- Everywhere else a notice with a button appears, because somebody may be reading or typing, or a credential may be on the screen. Going to 「現在」 or another period of the history reloads as well, since only the address matters there.
- Before a reload, the app checks that the server really gives a page, and it reloads by itself at most once in 10 minutes.

**An installed app** has neither an address bar nor the buttons of a browser. So every screen has a way to others, there are no links to other sites, and only there 「アカウント」 has 「画面を再読み込み」. Keep the edges free with `env(safe-area-inset-*)`, and leave the status bar of iOS as it is: with `black-translucent`, its text is always white and cannot be read in light mode. The icons are made from `web/public/icon.svg` with `pnpm icons`; a test checks that they match.

**Scrolling**: the page does not move beyond its ends, since the bars would move with it, except in the browser of a phone, where pulling it down loads it again. On touchscreens, the page has no scrollbar.

## Glossary

Texts are short, polite (「です・ます」) and explain the technology only where a decision depends on it. These words are fixed. The last column has words that were decided against.

| Word | Meaning and use | Not |
|---|---|---|
| 住まい | A home (`site`) as something in the app. In ordinary phrases such as 「家で使った分」, 家 stays | 家, 軒 (count with 「か所」 or 「一つ」) |
| 所有者, 共有している相手 | Owner, and the people with whom a home is shared | 住まいの所有者, 見られる人, 閲覧者 |
| 招待された人 | Who receives an invitation | 招待した人 |
| 未使用 | Not used yet, of invitations, links and credentials. 「招待中」 only as the short value of a row | 使われていない |
| ユーザー | Everybody with an account, also as the one who is invited to the server | 利用者 |
| 端末 | The phone or computer with which the app is used. 「ほかの」 in hiragana | 他の端末 |
| 蓄電システム, 機器 | The device: the first in headings and where it is mentioned first, the second afterwards | – |
| コレクター | The collector. It is a name and never replaced by a description, for nobody. What has a power supply and a clock is 「コレクターを動かしているコンピューター」. Where an owner meets it first, it is explained once: 「住まいの中で蓄電システムの値を読み取るプログラム」. Names of commands and files stay as they are | collector in Latin letters, names of its role |
| ログアウトする | One logs out *from* a device: 端末から | 端末をログアウト |
| 取り消す, 解除する, 失効させる, 外す | For, in this order, an invitation, sharing, a credential, the device. Who sees a shared home does 「共有から抜ける」 | 住まいから抜ける |
| 確認する, 再起動する, バージョン | Check, restart, version | 確かめる, 起動し直す, 版 |
| 含まれている | Of the energy of some time that is in a total or a bar | 「含む」 at the end of a sentence, 入っている |
| 途切れる | Of times without readings. 「一部欠測」 is only the mark beside a heading | 欠測 |
| 消費 | What the house uses, in every place, also in the middle of the picture of the flows | – |
| 発電, 買電, 売電, 充電, 放電, 残量 | Generated, bought, sold, charged, discharged, charge | – |
| 直接使った分 | Generated energy that was neither charged nor sold. Together with 「充電」, it is what 「自家消費率」 counts | 自家消費 (has both), 直接消費 |
| 電力, 電力量 | Power in kW, energy in kWh | – |
| 自給率, 自家消費率 | Self-sufficiency, self-consumption | – |
| グリーンモード, 売電モード, 蓄電池充電, その他のモード | Green mode, selling mode, manual charging, any other one. The first three are the names of the vendor's app | – |

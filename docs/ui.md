# User interface

The web app is in Japanese only. Its everyday screens are 「現在」 (the present), 「履歴」 (the history) and 「お知らせ」 (what goes on and what has happened); everything else is under 「設定」, 「アカウント」 and 「サーバーの管理」. This document has the rules that hold across screens and the reasons behind them. How a screen looks is best seen by [running it](development.md#running-everything). What the values mean is in [data.md](data.md).

## Principles

- **An old value must never look like a present one.** See the next section.
- **A missing value is not made up.** A line has a gap where nothing was measured, a missing amount is 「－」, and an amount that is only partly right has a mark and an explanation.
- **One colour stands for one thing on every screen**: orange for solar, blue for the grid and what is bought, green for the battery and what is charged, purple for the house. What is sold (pink) and discharged (yellow-green) differs from its opposite in totals, tables, bubbles and charts, and in the picture of the flows. A name is always beside it, and everything else, such as buttons, marks and differences, is neutral. The colours are in `web/src/styles/tokens.css`, with a contrast of at least 3:1 and tested for colour blindness; check both light and dark after a change. The vendor's app uses the same colour for different things, which is hard to read.
- **Units never change**: power in kW with two decimals, energy in kWh with one. A value that jumps between W and kW is misread.
- **Shares of energy have one rule on every screen** (`web/src/energy/split.ts`): 「99%以上」 if a little is lacking and 「1%未満」 if there is only a little, never 100 % or 0 %, while an amount shown as 0.0 counts as nothing.
- **The same thing has the same name everywhere** ([glossary](#glossary)).
- **Nothing moves while somebody reads or touches it.** The place for a value is there before the value, and a number may change its length without moving anything else.
- **Phone and computer have the same functions**, only laid out differently.
- **Somebody who knows the vendor's app should find their way**: the same cross-shaped picture of the flows at first, the same names of the modes, and everything from its history above 「詳しく」.

## Old and missing values

「リアルタイム」 is shown only if the collector is connected, the device is found and the value is at most 10 seconds old. If one of the following is true, a notice says why and when the last reading was, and the values turn pale, the lines stop, and the remaining time is hidden. Only the first one is shown, because nothing is known about what is behind it, and because a problem with the server must not be taken for a fault at home:

1. The browser cannot reach the server, for 10 seconds or more.
2. The collector is not connected.
3. The device does not answer, or another one or several were found.
4. The last reading is more than 3 minutes old, for an unknown reason. There should be one every minute.

- **No false alarm.** After opening a page, returning to it, or a recovery, 2.5 seconds pass before anything is judged, since the first value usually comes in this time. While the server expects the collector back (`connecting`), there is only 「コレクターの接続待ち」 without a notice, because the user can do nothing.
- Old values stay visible with their time. A fault or a time without the grid that is known only from an old reading is told in the past tense, with its time.
- Totals and curves are fetched separately from the live values, so they show their own time (「15:20時点」) if they have not been updated for 3 minutes.
- **Notes that are needed to read a value right** are short and directly below it. Several are folded into one line that says how many there are; otherwise they would push the charts off a phone. The mark at the heading and this line are always visible.
- What is never folded: problems, that there is no reading yet, what a button is going to do, and who will see what.

## The present

- The flows are shown in one of [three pictures](#pictures-of-the-flows). All show only measured values, so nothing has to be estimated, such as how much solar power goes into the battery.
- **Every layout has the same content**, except for the full view and the clock, which only a dashboard has. Elsewhere the battery has a card of its own below the picture, and the ring around it has no number, so that the charge is written once.
- The two requests for the cards at the bottom are made only while somebody is near them, and never by a hidden page. Their place is there before.
- 「リアルタイム」 has a dot that fades in and out every 2 seconds, to show that the values are alive.
- 「今日の推移」 is shorter than the day in the history: it has no chart for the power of the battery, because the charge already shows it, but the bubble has all values.
- The direction of a flow is shown with arrows, a slow movement and the name (「買電」 or 「売電」, 「充電」 or 「放電」), its size with the width of the line, up to 6 kW. What is shown as 0.00 kW is a thin grey line. If a value is not known, there is no line, because a thin one means that nothing flows. (「合流」 has bands instead.)
- 「充電中」, 「放電中」 and 「待機中」 follow the measured power, not the state that the device reports, which changes later and would contradict the picture.
- The charge in percent is that of the device (`E4`), as in the vendor's app. The energy beside it is what can really be used (`A5` of `A3`), not the rated capacity, which can never be used completely. The two can differ by a few points.
- The remaining time is shown only if it fits the present state, since it is calculated from the last 15 minutes. The times of the mode are shown only if they are those of the present mode: during manual charging, the device still gives those of the last automatic one.
- **Without the grid** there is a notice 「自立運転中です」. It never speaks of a power cut, because the device does not say why. If the connection was lost since, it says that the present state is not known.
- Which day is 「今日」 follows from the clock of the server and the time zone of the home, never from the clock of the browser. At midnight an open page changes to the new day, even without a connection.
- **前日比** compares the hours that are over with the same ones of yesterday, by the rules of the [comparison](#comparison). Beside the heading is which hours these are.
- Today's totals are newer than the days that the week and the month are made of. They take the place of today there, so that one amount never has two values on the screen. With them, the month and today's bar get old; what is over does not.
- 「今日の最大」 includes the present reading, since the curves come up to a minute later.
- 「システム」 says only what is known: 「異常なし」 means that the device reports no fault. After a loss of the connection its values become 「－」 together.

### Pictures of the flows

「標準」 is the cross with the house in the middle, 「合流」 joins what comes in and divides it again, and 「風景」 is a house under the sky. A button in the card changes them. The choice is kept in the browser and not with the account, because a display on a wall and a phone can differ.

- All of them have the same words for screen readers, which a test compares, except that 「標準」 says 「太陽光」 where the others say 「発電」, as it is written in them. `present/pictures.tsx` has the list.
- If a picture cannot be loaded, 「標準」 is shown and the list says so. It is tried again by itself. The same goes for 「風景」 with high contrast, where scenery would only disturb.
- **「合流」 claims no more than is known.** The bands of a side are shares of the sum of that side, and nothing says which part goes where. If one value of a side is unknown, the side has no shares. 「合計」 is the sum of the sources. It is left out if the two sides differ by more than 0.03 kW, because the values of the device are [read one after the other](device-protocol.md) and often differ a little; with less tolerance it would flicker.
- **「風景」 is decoration around the same numbers.** Light and panels follow the generated power, the windows the used one. The hour is that of the home, by the clock of the server. Sunrise and sunset are those of the place of the home, or without a postal code those of the middle of Japan, up to an hour off elsewhere. The same goes for the moment until the server has answered, so near sunrise and sunset the sky of a home far from there can change once, soon after the page was opened. The sun and the moon come up on the right and go down on the left: the house faces south and is seen from there, so the east is on the right. That time goes the other way in the charts does not matter. The moon is up when it really is, for the same place, but is only drawn after sunset, and not at all around new moon. Its phase is the real one, with the right side lit while it waxes and the left one while it wanes, as people in Japan see it when they look up. By the directions of the picture it would be the other side, but that would seem to be a mistake. Old values have no hour, sun, light, weather or movement. A battery with an unknown charge is hatched and not empty.
- In 「風景」 the texts are placed first, and the sky gets what is left. Its colours are not data, so they are in its own style sheet and not in `tokens.css`. A clear day has a bright blue sky in the dark theme too, since in subdued colours it looked gloomy. It is only as deep behind the texts as they need.
- **The weather is what the server [knows or guesses](data.md#weather)**, as clouds, rain and snow in 「風景」. `scene/cover.ts` decides what is shown of it.
  - Up to 40 % there are a few small clouds, then others with a large one among them, and from 85 % on a ceiling of the same clouds in grey, larger than the card, which hides the moon and the stars. All of them are lit from above on the side of the sun, or in the middle at night, and in the shade below, since in one colour they looked like paper. The sun shines through a cloud in front of it, so one always sees where it is. Rain and snow always have the ceiling and three strengths. In the light theme the sky is darker while it snows, or white flakes would look like an overcast sky from some distance.
  - **Unknown is not clear.** The picture then has nothing of it at all. That is usual without a postal code, also by day: there is no guess at night, early and late. So nothing may say that a sky without clouds is a clear one. Only the link to Open-Meteo tells the two apart.
  - **The weather never says how much light there is.** Panels follow the generated power alone. So do the rays, but a grey ceiling lets none of them through with a few hundred watts, where they would look like a lamp in the clouds, and all of them from about 3.3 kW on, together with the sun behind it. The forecast is for some square kilometres and the power is from here, so both can be right.
  - No scattered cloud, line or flake is ever behind a text, only the greys of the ceiling, which are close to each other. A change takes 4 seconds, and what cannot be seen is not in the page. What was known before is there at once, as after coming back from another screen.
  - It is asked for only while 「風景」 is shown and somebody looks, every 15 minutes, or after a minute if there should be a forecast and is none. An answer counts for half an hour, but the place of the home in it stays. An error is not told, since this is decoration.
  - 「天気：Open-Meteo」 is a condition of its licence, wherever its weather is shown and only there. It is in the line of the button, so nothing moves when it comes or goes. With large text on a phone that has no room for it, and it has a line below the times, which is kept free without it as well.
- The light is brightest at the sun and nearly white. Brightest at the roof, it looked like steam, and in a warm colour like smoke.
- In 「風景」 a line with a flow is never thin, and small arrows go along it, because it is short and has much around it. Its direction has to be clear at a glance.
- **While the battery is charged or discharged, light flows along its charge**, in the bar, the ring and the cabinet of 「風景」: onwards when it grows, back when it shrinks. Two waves follow each other at an even speed, and one of them can always be seen, since a pause would look as if the battery had stopped. They stay on the filled part and fade before its ends: beyond it they would look like more charge, and a bright end would look like less.
- **They may be open all day**, so only position and opacity move. An animated `stroke-dashoffset` around corners is painted for every frame. Clouds, rain and snow are elements of their own and not parts of a drawing, because some browsers draw all of that anew for each step. The layers of the rain begin their pattern again at the same moment, since each beginning wakes the page. New values change attributes and never begin a movement again.

### As a dashboard

On a PC, 「現在」 shows everything at once, as high as the window, so that it can hang on a wall. `present/layout.ts` chooses between three layouts: narrow, wide, and this one from 84 × 50 em on, 89.5 × 50 em beside the collapsed menu, or 99 × 50 em beside the open one.

- The outer columns are equally wide, so that the charts are in the middle.
- **The choice follows only from the window and the menu**, never from what is shown. Otherwise, a layout could change what it depends on and flip back and forth.
- With less height than 62 em, or with a band, everything is closer together. If that is still not enough, the page scrolls and nothing is cut off.
- Beyond 1920 × 1080 the cards grow with the window, through the font size of the page and `--px` (`tokens.css`). So sizes on this screen are in `rem` or `--px`, never in `px`. Nothing becomes smaller than usual.
- **The menu does not grow with them**, or it would jump when one goes to another screen. To stay level with it, the heading line and the distances around the dashboard do not either. What is in the menu or in that line (`data-usual`) counts in `var(--rem)` instead of `rem`. In the full view there is no menu, and everything grows.
- **Numbers that change must not move anything else.** Their places are as wide as the longest value.
- A long name of a home is cut with 「…」 only here, and is complete as a title and for screen readers.

**The full view** (「全画面で表示」) hides the menu and keeps the display awake.

- It is `?view=full` in the address, so it survives a reload after an update. The browser does not give all of the screen by itself again, which needs a press of the button.
- 「メニューを表示」 brings the menu back as it was, open or collapsed.
- It ends with the button, with Escape and when another screen is opened, but not when another home is chosen. It is offered only if the dashboard has room on the screen without the menu.

### On a phone

- The picture is as high as the first screen allows with the whole card of the battery below it. On small phones, and in a browser with its bars, it has its least height, and the page scrolls.
- **Notices are one line above the bar at the bottom**, because they can stay for hours and would push the values off the screen as bands. A touch shows all of them with what to do, and a link to 「お知らせ」. The time of the last values stays beside 「最終更新」, so nobody has to open anything to see how old they are. Before there are any values, the notice is what the screen is about, and stays a band.

## The menu of a PC

- Two cards, level with those of the dashboard. The upper one has the chosen home as the heading of its screens, but only if there are several homes. The lower one has the button to collapse the menu, and the account.
- **Collapsed, only the icons are left, and none of them moves**: hidden words keep their room. Screen readers keep all words, and the names beside the icons are decoration.
- The width is not animated, because the charts would be laid out many times.
- The state is kept in the browser, for all screens and tabs.
- Beside it, every screen that does not fill the window is in the middle of what is left, open or collapsed.
- Homes with the same name have their owner beside them, wherever one can be chosen.

## 「お知らせ」

What goes on in a home, and what has happened: `/sites/1/notices`, for owners and viewers. What the list knows, and what not, is in [data.md](data.md#events).

- **「今」 has the notices of 「現在」**, made by the same code (`present/notices.ts`). 「異常はありません。」 is said only if the server, the collector and the device have just said so.
- **「これまで」** has the rest by day, the newest first. A row leads to the history of the day on which it began. There are no modes and no restraint.
- **Nothing is claimed that nobody has seen.** An end that is not known is not a recovery: 「その後は分かりません。」. If only steps of 15 minutes or an hour are left, there is only 「3:00～5:00の間」 with a note, because a fault of a minute would otherwise look like hours. That nothing was found never becomes that there was nothing, and the last line says since when disconnections are recorded.
- What is over by the stream can go on in the list for up to two minutes, since that goes by full minutes. Meanwhile the row says 「終わった時刻を確認しています」, or it would be in neither part.
- **「新着」** marks what was new when the page was opened, and stays as long as it is open. The older list is fetched at once but shown only on request, because after the server has been told, nobody knows what was new in it.
- **The server is told that everything was seen only once every new event is on the screen**, and never by a hidden page.

**The ways there** are a bell at the top of a phone, left of the account, and an entry in the menu of a PC. The bar at the bottom keeps its three entries. A long name of a home is cut instead of the bell, which leads to the last home beside screens that belong to none.

- **A dot** says that there is something new in the home that is shown. It is part of the icon and moves nothing, is neutral, because it is no alarm, and is always said in words too: 「お知らせ（新着あり）」. Collapsed, the name beside the icon says that as well.
- It is asked for in one place, at once and then each minute, but not by a hidden page, in the full view or on the page itself. It goes as soon as the server knows. Without an answer for 3 minutes there is none.

## The history

- **The address contains the period**, so that a reload and the back button work: `/sites/1/history/day/2026-12-24`, also with `week`, `month`, `year` and `all`. The selected day stays the same when the kind of period changes. Without a date it is the period that contains today, also after midnight. `?compare=previous`, `?compare=year` or `?compare=2025-12-03` selects a comparison. Weeks start on Monday.
- One can go up to today, not only up to the last reading, to see that there is nothing.
- **No values of one period below the date of another.** When the period changes, the old picture stays complete for up to 0.2 seconds. If the new data takes longer, the date changes and the numbers become 「－」.
- A part that cannot be loaded says so and is tried again, and the others are shown.
- A period that has ended is fetched again for 8 days after its end, because collectors send up to 7 days late.

### Charts

- Quantities with different units never share a chart with two axes. Charts below each other share the time axis. Opposites share a zero line, without a minus sign and each in its own colour: **above is what comes in (買電, 充電), below what goes out (売電, 放電)**, for lines and for bars. That is only drawn so; in the API and in calculations, what is sold is positive. A line along 0 has that of the grid or the battery, or that of the only direction that is shown.
- Averages of 15 minutes and of hours are drawn as steps. A slanted line would show changes that were not measured. The charge is drawn at the end of its step, because it is the last value.
- **Highest values**: the line is the average. For minutes, the highest value is added if it is at least 200 W and 10 % above the average; otherwise a kettle would seem small. For longer steps it is nearly always higher, so only the summary for screen readers has it.
- **The charge** has its energy (`A5`) beside the percentage in the bubble, as measured and not calculated from the percentage. Beside another period there is no room for it.
- **Bars** have a place for days that are still to come. A day without a reading is hatched, since a missing bar would look like 0. Days before the first reading are not missing and stay empty.
- **A bar after a gap is cut** if it contains the energy of the gap and is more than 1.5 times the scale of the normal bars, and has its value written beside it. Otherwise, one bar would make all others tiny. The energy is not divided among the days, because nobody knows when it flowed.
- **A short charge from the grid does not count for the scale** of the grid and of the battery. The device cannot be set to less than a minute of it each day, and that spike of about 3 kW would make all the rest small. If it is higher than the scale, the line is cut like a bar after a gap, with its value above it. Only the values tell it (`energy/shortCharge.ts`): up to 5 single minutes in a row in which clearly more goes into the battery than the panels generate, while power is bought. So a kettle and a charge of hours count as always. Where an hour or less is visible, it counts too, because then somebody wants to see it.
- The charge is not shown for months and years: nearly every day goes from empty to full.
- **Reading a value** works with the mouse, a finger, and the keyboard, for all charts of a period at once. A finger that just taps should not leave the page, so the bubble stays and has a link to the day. Moving up and down always scrolls the page. The bubble has the same width at all places of a chart, so that it does not jump: `roomFor` finds the widest texts.
- **Power or energy**: a day and a week begin with the curves of the power, and can show bars of the energy for each hour or day instead. The choice stays for other periods until the history is left. Longer periods have only the bars. An hour has no screen of its own, so nothing about its bar may promise one.
- **The keys of a legend are switches** if there are several. What is off keeps its place there with an empty mark and a line through its name, and the scale fits what is left. The last one stays on. A direction that is off is cut off at 0, since drawing it as 0 would be a value. The bubble and the summary keep all values. The choice belongs to its chart, stays for other dates and is not stored.
- The line at the selected place runs behind the legends between the charts, not through their words.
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

- **A chosen period stays the same while one pages**, so that many days can be compared with one. The period before and the one a year ago move along. It is of the same kind, and can also be the later one. If both are the same, a note takes the place of the differences, and nothing moves.
- A year ago means 52 weeks ago for a week, so that the days of the week match. The dates of the other period are always shown.
- **A period that is not over is compared with the same part of the other one**: today up to the last full hour, the others up to yesterday. The same applies if the other one is not over.
- Compared values are always sums of `energy`, by hours for a day and by days otherwise. Finished amounts would not say where something is missing.
- The difference is that of the numbers shown, so that it can be checked. It is not coloured as good or bad: for sold and bought it would be the opposite, and for the house neither. A percentage is only added if the other value is at least 1 kWh, both lengths are the same within 1 %, and it is at most 200 %. For the difference of two shares, 「99%以上」 counts as 99 and 「1%未満」 as 1. Where 「99%以上」 is beside 99 or 100 %, or 「1%未満」 beside 0 or 1 %, neither 0 nor 1 would be right, and it says 「ほぼ同じ」.
- **If the energy of one side is incomplete, there is no difference** (「－※」), and a note with the same sign says why. This concerns a gap at the start or end, the first reading of the home within the period, a replaced device, and a reset during a gap, if more than 1 % of the period and more than 3 minutes are affected. A gap in the middle does not matter. If a single quantity is missing, only that one has no difference.
- **Hours are compared by the clock**, not by their order. Where the clocks change, one has nothing beside it, and the bubble says so. Counted from midnight, all later ones would be beside a wrong hour.
- Where a legend is narrow, it only says 「比較」 or 「前日」, since the dates are above the charts.
- The other period is paler and wider behind the present one, with an outline or a dashed line of enough contrast.

### 「詳しく」

- The heat map is for weeks, months and years, and the average day only for months and years: a week has two days of a weekend, and an hour needs five. For a day the main charts show more, and for everything there are too many hours. Both are loaded when they come into view, or when they are opened on a phone.
- **Only hours that are completely known get a colour.** Others are grey and hatched, and future ones empty. `knownHours.ts` decides this for both parts.
- The shades are steps, so that they can be compared with the legend. Their range covers 99 % of the values, so that charging a car once does not make everything else look the same. So the same shade can mean another amount in another period.
- **No sentence says more than the data can support**: the busiest hour of the average day is named only if all 24 hours have 5 days, and equal numbers count as equal.
- Shares add up to 100 %. The axis of the capacity starts at 0, so that a small loss does not look dramatic, and so does that of the health, whose course is shown only if it has changed.
- A public holiday counts as a weekday, because the app has no calendar of them.
- The parts of the used energy are only those that follow from counters. Those of the generated energy have one estimate, 「直接使った分」, with a note that says what it assumes. If it cannot be right, the parts at home are 「－」 and their place in the bar is hatched, while 「売電」 and 「自家消費率」 stay.

### Reports

The history is for looking things up, a report is for reading: one page about a month or a year, which begins with a sentence and can be printed. Addresses are `/sites/1/history/report/2026-11` and `/sites/1/history/report/2026`.

- **Only for months and years that are over.** Up to the 8th day after the end it says until when values can still change.
- The way there is a button in the history of a month or a year. In the first 7 days of a month, 「現在」 also has a line about the new ones.
- **Every sentence comes from a rule in `report/statements.ts`**, is neutral, and says no more than was measured. Nothing is praised, and no reason is guessed.
- That there was no fault or restraint is limited to what was measured if readings are missing. That there was no time without the grid is never said, because the [data cannot tell](data.md#tiers).
- Missing times come from `periods`, never from counting readings: only so can their days be named.
- Other times are compared by the rules of the comparison. If the home began within the period, the report says from when on it speaks, and compares nothing.
- From today one says 「去年」, from the period on the screen 「前年」. An old report would name the wrong year otherwise.
- **On paper** there is one page of A4 for a month and two for a year. An installed app on an iPhone cannot print, so there is no button.

## Settings, account and administration

- An overview has a row for each subject with its present value, and leads to a detail with its own address. A detail has a link back to its overview, because an installed app has no back button.
- The account is the last row at the side of a PC, and the round button with the first letter at the top of a phone. Logging out, the licences and, for administrators, the way to 「サーバーの管理」 are on its screen. What can appear later than the rest comes last there; if the list of homes cannot be loaded, the message has its own button to log out.
- One filled button is for the main action of a screen or a question.
- Buttons with words are 48 px high like the fields, filled or not, and equally wide where they are a pair below or beside each other. Alone, a grey one is as wide as its text.
- What cannot be undone is confirmed with an explanation of what is going to happen. The focus is on the title, not on the button.
- **A credential or link that was issued** is only in the memory of the page that issued it, and gone when the page is left. If it is revoked or used, the page says so and does not show it any more.
- **The postal code** has a page of its own, only for the owner. It says what it is for, that viewers see the weather but not the code, and what Open-Meteo gets. It promises no accuracy, because [there is none](../crates/server/data/SOURCES.md). It is taken in every usual way of writing, with 〒, a hyphen or full-width digits. Removing it needs no question, since it can be entered again. The code is never in an address or stored in the browser.
- **If an answer did not arrive**, the page says that the outcome is not known, and how to find out. Sending again could create a second home that cannot be deleted.
- **Adding a home**: the steps follow from the state on the server, not from what the page remembers, so they can be continued later or on another device. The time zone is always Japan, where the device is sold. The first device is registered without a question, so the last step asks whether it is the right one. See [collector.md](collector.md#which-device-belongs-to-a-home).
- A new password is typed twice, because only an administrator can help after a typing error. The rule is visible before typing, pasting is allowed, and nothing is cut off. The fields are marked for password managers, and spelling is not checked, because that can send the text elsewhere.
- Pages of links for invitations and passwords have no menu, and work whoever is logged in. They say first who invites to what.
- If sharing ends while somebody is watching, that is explained and not treated as an error.

## Sizes and accessibility

- The layout for computers starts at 60 em (960 px with the usual text), so large text gets the layout of phones earlier. The smallest width is 320 px. Numbers are never cut off.
- On phones the page itself cannot be zoomed, by the user's decision, since it is used like an installed app. Sizes follow the text size of the browser, but an iPhone does not pass on that of its system. Two fingers still zoom the charts. Safari only respects `touch-action` for this, and text fields need at least 16 px, or iOS zooms in on them.
- What can be touched is at least 44 px high.
- Everything also works with the keyboard and a screen reader: charts are sliders with a summary, and a new period is announced. Values that change all the time are not read out, and a notice is read out once.
- Colour is never the only sign. With high contrast of the system (`forced-colors`), surfaces get borders, and the colours of data stay.
- Movement stops if the system asks for less of it.
- **Light or dark** is that of the system, unless one of them is chosen in 「アカウント」. The choice belongs to the browser, so that a display on a wall can stay dark. `data-scheme` of the page says which one it is, and style sheets go by that and never by `prefers-color-scheme`. A small script of its own (`src/early.js`) sets it before the first paint, or a dark page would begin with a white flash. While the system forces its own colours upon the page, the choice does not count, because the background is that of the system.
- **Paper is always light** and keeps the layout of the screen, with smaller text and the name of the home. The flows are 「標準」 there, and cards that were not loaded are left out, since 「－」 would look like a missing value. Look at a PDF from Chrome after a change, upright and across.
- A small window of a PC shows the numbers of the picture without scrolling: its card is never higher than the window.
- A control that has reached its end is `aria-disabled`, not `disabled`; otherwise it would lose the focus. If something with the focus disappears, the focus goes to what took its place.
- **A number and its unit stay on one line.** Use `withUnit` of `web/src/format.ts`. Safari even breaks lines within 「12月」.
- **No space between Japanese and numbers or Latin letters**: 「約2時間」, 「62%」, 「aliceさん」. Only units in Latin letters have one (「5.2 kWh」), and two things that merely stand beside each other, such as a date and a time (`sideBySide`). `text.test.ts` finds what breaks either rule.
- Colours, sizes, radii and distances are only in `tokens.css`, and shared parts in `web/src/ui/`. Style sheets of a screen only place them. Areas and distances separate things, not outlines. Tiles with totals have a padding of `12px 14px` at every width.
- What fills a row or goes around it (hover, pressed, focus) has the shape of the row: square, with the radius of the card only at the first and the last one.
- A list to choose from is our own with a mouse (`ui/ListBox.tsx`), because that of macOS is not aligned with its control, and that of the system on a phone. The same goes for choosing a day or a week (`history/Calendar.tsx`).
- Escape and a press beside it close only what is on top: a list first, then the dialog that it is in.
- **The ranges of container queries for one property must not overlap.** Otherwise, the order of the rules decides, and a rule for narrow places can win in a wide one.

## 「通知」

「アカウント」 → 「通知」, `/account/notifications`: whether this device gets notifications, of what in each home, and a test. What is told and when is in [data.md](data.md#notifications).

- **「オン」 only if three agree**: the browser allows it, it has a subscription for the key of the server, and the server knows exactly that one. Each of them can change alone. Every other state has a text of its own (`web/src/notifications/device.ts`), and if the server does not answer, it is not known.
- That the server has none comes before everything else, so that nobody adds the app to the Home Screen for nothing.
- **The permission is asked for only in the press of the switch**, and directly: after anything that takes time, an iPhone would refuse it. Nothing else in the app ever asks or advertises it.
- What has come apart is put right without a question, after a start, a login, and when the app is shown again after an hour, but only for a user who had turned it on there.
- 「送りました」 after a test means that the push service has it, not that it has arrived. The text says so.
- **It is no safety alarm**, and the page says that, and when nothing comes.
- A switch (`ui/Switch.tsx`) is neutral and has its state in words beside it.
- **The service worker shows every message**, also one that it cannot read, because browsers take the permission away otherwise. Safari from 18.4 on shows them without it.
- **A press** leads to 「お知らせ」 of the home. It uses a window that is open only if that shows a screen on which nothing can be lost, which the page decides (`useWorkerOrders.ts`). A new screen with something to type is not in its list, and so is safe by itself.

## Connection to the server

- **Only 「現在」 and 「お知らせ」 use the stream, and only while they are visible.** A hidden page would use the battery of a phone every second.
- The app reconnects by itself, not `EventSource`, which gives up after an error. Pauses grow from 1 to 30 seconds, shortened at random. If nothing arrives for 35 seconds (two pings), the connection is dead, and events that still arrive are ignored: after a sleep, a device can deliver old ones.
- `EventSource` does not say why it was refused, so `current` is asked. A 401 leads to the login and a 404 to 「住まいが見つかりません」.
- The age of a value grows by the larger of `performance.now()` and the clock, because the first stops while a device sleeps and the second can be changed.
- `online` of the browser only leads to another attempt, and `offline` is ignored. Both are often wrong.
- Totals and curves are fetched 15 seconds after each full minute. The averages of the minute are ready then (a test of the server checks this).

## Installed app, offline and updates

- The app can be installed (PWA). Service workers need HTTPS or `localhost`; without them, everything but notifications works.
- **Only the program is stored, never data.** No answer of the API and no address is kept, so nothing is left for the next user after a logout. Without a connection there is only the name and the reason, not even an old value or the menu.
- **The page of the server comes first**, and the stored one only if there is no answer within 3 seconds or an error of 400 or more. Otherwise, an old page would use a new API after every update. 401 and 403 are shown, since they may be the login of a reverse proxy.
- The service worker (`web/src/worker/`) checks version and content of every file before it stores them, and keeps the files of one former version for tabs that are still open.
- **If the service worker is broken**, start the server with `--no-service-worker`, or `NO_SERVICE_WORKER=on` in the [`.env` of the deployment](deployment.md#settings). Browsers then remove it by themselves, and their registration for notifications with it.

**Updates.** Every answer of the API says which version of the pages the server has. If it differs:

- 「現在」 reloads by itself after 5 minutes without input, since it may hang on a wall.
- Everywhere else a notice with a button appears, because somebody may be reading or typing, or a credential may be on the screen. Going to 「現在」 or another period of the history reloads as well, since only the address matters there.
- Before a reload, the app checks that the server really gives a page, and it reloads by itself at most once in 10 minutes. For a part of the program that is missing, it does so only once for each build.

**An installed app** has neither an address bar nor the buttons of a browser. So every screen has a way to others, the few links to other sites (`target="_blank"`, with `rel="noopener noreferrer"`) open beside it, and only there 「アカウント」 has 「画面を再読み込み」. Keep the edges free with `env(safe-area-inset-*)`, and leave the status bar of iOS as it is: with `black-translucent`, its text is always white and cannot be read in light mode. The icons are made from `web/public/icon.svg` with `pnpm icons`; a test checks that they match.

**Scrolling**: the page does not move beyond its ends, since the bars would move with it, except in the browser of a phone, where pulling it down loads it again. On touchscreens, the page has no scrollbar.

## Folders

In `web/src/`, some folders are there for the others and must not know them. `web/build/folders.test.ts` checks this:

- **`ui` has what several screens share, and `charts` draws.** What they show is passed in: they know neither homes nor the session, nor where a value comes from. `charts` knows `ui`, and `ui` no other folder.
- **`energy` has the rules for power and amounts.** It serves the present and the history, and imports neither.
- **`history` is also the library of periods** (`period`, `rows`, `notes`, `compare`, `usePeriod`). The present, 「お知らせ」, 「詳しく」 (`history/details`) and the reports (`history/report`) use it, and it never imports them. The reports also use 「詳しく」, but not the other way round.

`pages` has a screen for each address and puts it together from the others. The rest know each other in places, such as `session` and `live`.

`ui/ui.module.css` has to come before every other style sheet of a part, since those say more about the same elements, and with equal weight the later rule wins. The order follows the imports, so `main.tsx` begins with it.

## Glossary

Texts are short, polite (「です・ます」) and explain the technology only where a decision depends on it. These words are fixed. The last column has words that were decided against.

| Word | Meaning and use | Not |
|---|---|---|
| ひだまり | The app itself, everywhere users see it. In a sentence always in 「」, since it is a common word (a place in the sun). `web/src/name.ts` | Nichikon, which reads like the name of the manufacturer |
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
| お知らせ | What goes on or has happened, as a screen, and all notices of 「現在」 together on a phone. More than one: 「ほか1件」 | 通知 |
| 通知, テスト通知 | What the phone or computer shows, and the page where it is turned on | お知らせ |
| 通知サービス | The push service, only where it is the reason that something failed | プッシュサービス |
| 登録 | Of a device or a postal code for a home, and of users. Not of notifications: 「通知をこの端末に送る設定」 | – |
| 今, これまで | The two parts of 「お知らせ」. A notice does not end, only what it is about | 終わったお知らせ |
| 新着, 新着あり | Not seen yet, in 「お知らせ」 | 未読 |
| これより前のお知らせ | The older list | 以前のお知らせ, which means nearly the same as 「これまで」 |
| 含まれている | Of the energy of some time that is in a total or a bar | 「含む」 at the end of a sentence, 入っている |
| 途切れる, 測定の途切れ | Of times without readings. 「一部欠測」 is only the mark beside a heading | 欠測 |
| 消費 | What the house uses, in every place, also in the middle of the picture of the flows | – |
| 発電, 買電, 売電, 充電, 放電, 残量 | Generated, bought, sold, charged, discharged, charge | – |
| 直接使った分 | Generated energy that was neither charged nor sold. Together with 「充電」, it is what 「自家消費率」 counts | 自家消費 (has both), 直接消費 |
| 電力, 電力量 | Power in kW, energy in kWh | – |
| 自給率, 自家消費率 | Self-sufficiency, self-consumption | – |
| 自立運転, 自立運転中 | The home runs without the grid. 「自立」 only as the name of a lane. Of a moment 「自立運転中でした」, beside a span of time 「自立運転をしていました」 | 停電中 |
| 系統, 連系中 | The grid, in the picture of the flows and in 「システム」. There it is 「連系中」 or 「自立運転中」 | 電力会社との接続 |
| 電池の健康度 | State of health in percent | 健康状態, 劣化状態, SOH |
| 異常なし, 異常あり | What the device reports of faults | 正常 |
| 別の機器を検出, 複数の機器を検出, 応答なし | What the collector found, in 「システム」 | 別の機器 alone |
| 現在 | The name of the screen, also as a dashboard. For the moment itself 「今」 | 看板, ダッシュボード |
| 全画面で表示, 全画面表示を終了, メニューを表示 | Begins the full view, ends it, and ends it where the browser has not given all of the screen | – |
| メニューを畳む, メニューを広げる | Only changes the width of the menu | メニューを閉じる, メニューを開く |
| 図の切り替え, 図を切り替える | The list of the pictures of the flows, and its button | – |
| 標準, 合流, 風景 | Names of these pictures | – |
| 天気 | What is in the sky of 「風景」. 「空の様子」 where the hour is meant as well. 「天気予報」 only to explain where it comes from with a postal code | 気象, 天候 |
| 雲の量, 推測 | What is guessed from the generated power without a postal code. Not 「推定」, which is for 「直接使った分」 | 雲量, 予測 |
| 郵便番号 | Of a home. It is 登録, 変更 or 削除, and 「未登録」 without one | 住所, 〒 alone |
| おおよその場所 | Where a postal code is, as far as that is known. Only this goes to Open-Meteo | 位置情報, 「約5km」, which would promise something |
| データの提供元 | Open-Meteo, 気象庁 and GeoNames, under 「ライセンス」 | – |
| 合計 | In 「合流」, what comes in altogether | – |
| aliceさん | A user, wherever they are spoken of. Without 「さん」 only the user name itself: 「ユーザー名」, the lists of users, 「aliceとしてログイン」 | alice alone |
| 外観 | Light or dark, with 「自動」, 「ライト」 and 「ダーク」, as in the systems | テーマ |
| 前日比 | In 「現在」 | 昨日比 |
| ポイント | Difference of two percentages | pt, % |
| 11月30日の週 | A week, by its first day | 「11月30日～」 alone |
| レポート | Of a month or a year | 月報, 年報 |
| ハイライト, 出来事 | Parts of a report, with 「この月の」 or 「この年の」 | 記録, which is only what is stored |
| 発電が最も多かった日 | Also with 消費, 買電 and 月 | 最も発電した日, 最も買電した月 |
| 10日分, 計10日 | A number of days where a date could stand | 「10日」 alone |
| グリーンモード, 売電モード, 蓄電池充電, その他のモード | Green mode, selling mode, manual charging, any other one. The first three are the names of the vendor's app | – |

# The device: ECHONET Lite of the ESS-T6XG1

This is the reference for what the Nichicon ESS-T6XG1 (manufacturer code `00006C`) says over ECHONET Lite. What Nichikon makes of these values is in [data.md](data.md), and how the collector asks for them is in [collector.md](collector.md).

Unless something else is stated, the observed values were read from a single real device within little more than a minute from 2026-12-23 00:12:49. It was night: no generation, the battery discharged at about 230 W, and about 30 W were bought from the grid. From 09:11 to 09:23 on the same day, the device was observed while it generated and charged (9.3). **Selling has not been observed yet**, and of standby only what is said below for an empty battery.

## 1. How certain a statement is

| Mark | Meaning |
|---|---|
| Confirmed | Supported by measurements on this device. A limited range is given in brackets. It does not mean that the value was compared with the display of the device (ES-R8) or the vendor's app |
| Standard | The value can be read as the standard defines it, but was not compared with a display or the real state |
| Reported | Other users have reported it, possibly for another model or under other conditions |
| Inferred | A hypothesis, for example from the pattern of the values. Do not build on it |
| Unknown | There is not even a hypothesis |

## 2. Data model

- A **node** is one device with an IP address.
- An **object** (EOJ) is a functional unit in a node. Its three bytes are class group, class and instance number.
- A **property** (EPC) belongs to an object and has a one-byte code. Its value is called EDT. All numbers are big-endian.

The device is one node with these four objects:

| EOJ | Class | Used for |
|---|---|---|
| `0EF001` | Node profile | Discovery, list of the objects |
| `027D01` | Storage battery | Charge, charging and discharging power, cumulative charged and discharged energy |
| `027901` | Household solar power generation | Generated power, cumulative generated and sold energy |
| `02A501` | Multiple input PCS | Power on the AC side of the PCS. The vendor-specific `F5` has grid and house power, `F6` the cumulative bought and sold energy |

The three device objects say that they follow the APPENDIX in Release Q rev. 1 (EPC `82`). What is marked "Standard" here follows that version as a rule. The machine readable version (MRA 1.3.2) was used as well.

## 3. Communication

| Item | Fact | Status |
|---|---|---|
| Transport | UDP, one frame in each packet | Confirmed |
| Destination port | 3610 for requests, answers and notifications. An answer goes to 3610 even if the request came from another port. Its source port is not necessarily 3610 | Confirmed (requests and answers) |
| Multicast | `224.0.23.0` | Confirmed |
| Several properties in a request | All properties in `9F` of an object, up to 52, can be read with one request. The answer takes 7 to 14 ms | Confirmed |
| How often values change | At about one reading a second for 50 seconds while discharging, `D3`, `E7` and `F5` changed every time, so they are apparently updated at least once a second. While generating and charging, with a reading about every 1.4 seconds, `D3` changed in 97 % and the solar `E0` in 93 % of the readings | Confirmed (discharging, charging) |

- **Port 3610 is needed exclusively.** The device always answers to port 3610, so only a program that listens there gets the answers. Match an answer by its source address, not by its source port.
- **There is neither authentication nor encryption.** ECHONET Lite does not define any and leaves it to the layers below, and the device did not ask for any when it was read. So everybody in the same network can read the values and forge answers, and can possibly write the properties that accept Set. Never expose the port of the device to the internet, and keep devices that are not trusted in another network.

## 4. Frames

| Offset | Length | Field | Content |
|---|---|---|---|
| 0 | 1 | EHD1 | Always `10` (ECHONET Lite) |
| 1 | 1 | EHD2 | Always `81` (specified message format) |
| 2 | 2 | TID | Connects an answer with its request: both have the same value |
| 4 | 3 | SEOJ | Source object |
| 7 | 3 | DEOJ | Destination object |
| 10 | 1 | ESV | Kind of service (4.2) |
| 11 | 1 | OPC | Number of properties that follow |
| 12 | variable | EPC, PDC, EDT | Code of the property, number of bytes of its value, value. Repeated OPC times. A Get request has PDC `00` and no EDT |

### 4.1 Example

This reads the charge (`E4`), the power (`D3`) and the operating state (`CF`) of the battery at once. The TID is made up, and the answer is put together from observed values; it is not a recorded packet.

The client uses the controller (`05FF01`) as SEOJ:

```
10 81  00 01  05 FF 01  02 7D 01  62  03  E4 00  D3 00  CF 00
│      │      │         │         │   │   └ three pairs of EPC and PDC (= 0)
│      │      │         │         │   └ OPC = 3
│      │      │         │         └ ESV = Get
│      │      │         └ DEOJ = battery
│      │      └ SEOJ = controller
│      └ TID = 1
└ EHD1, EHD2
```

In the answer, SEOJ and DEOJ have changed places:

```
10 81  00 01  02 7D 01  05 FF 01  72  03  E4 01 22  D3 04 FF FF FF 18  CF 01 43
                                  │   │   │         │                  └ 0x43 = discharging
                                  │   │   │         └ 4 bytes, int32 = -232 W (discharging)
                                  │   │   └ 1 byte, 0x22 = 34 %
                                  │   └ OPC = 3
                                  └ ESV = Get_Res
```

### 4.2 Services (ESV)

| ESV | Symbol | Use |
|---|---|---|
| `62` | Get | The only request that the collector sends |
| `72` | Get_Res | All properties could be read |
| `52` | Get_SNA | Some or all of them could not be read |
| `73` | INF | Notification, for example of a changed value. Can arrive at 3610 without having been asked for. Not used so far |
| `63`, `74` | INF_REQ, INFC | Request for a notification, and a notification that wants an answer. Not used |
| `60`, `61`, `6E` | SetI, SetC, SetGet | Writing. **Not implemented, on purpose** |

When receiving:

- **Values in a `52` are usable.** Properties that could be read have their value, the others have PDC `00`. If the device cannot handle all of them, for example because of the length of the message, it answers only those that it got to, from the first on, and OPC can be smaller than in the request.
- **A request to an object that does not exist gets no answer.** That cannot be told from a timeout.
- **Match an answer by source IP address, TID, SEOJ and ESV**, because notifications and answers to other requests arrive at the same port.

## 5. Property maps

Every object lists its properties: `9D` those that are announced when they change, `9E` those that accept Set, `9F` those that accept Get. The first byte is their number, which decides about the format of the rest.

**Fewer than 16**: the codes themselves. The `9F` of the node profile:

```
0C  80 82 83 88 8A 9D 9E 9F D3 D4 D6 D7
└ 12 properties
```

**16 or more**: a bitmap of 16 bytes. If bit `b` of byte `i` (counted from 0) is set, the property `0x80 + 0x10 × b + i` exists. Mind that the codes run along the columns, not the rows. The `9F` of the solar object:

```
23  FD F9 1D 59 08 80 01 02 43 01 01 00 01 03 02 02
└ 35 properties
```

| `i` | Value | Bits (b7 → b0) | Properties |
|---|---|---|---|
| 0 | `FD` | `11111101` | `80` `A0` `B0` `C0` `D0` `E0` `F0` (b1, which is `90`, is missing) |
| 1 | `F9` | `11111001` | `81` `B1` `C1` `D1` `E1` `F1` |
| 2 | `1D` | `00011101` | `82` `A2` `B2` `C2` |
| 15 | `02` | `00000010` | `9F` |

The number of bits set in all 16 bytes is the number at the start (35).

These are the maps of the real device. Every property in a `9F` could really be read.

| EOJ | `9D` (announced) | `9E` (Set) | `9F` (Get) |
|---|---|---|---|
| `0EF001` | `0280D5` | `00` | `0C808283888A9D9E9FD3D4D6D7` |
| `027D01` | `0C808188AAABC1C2CFDAF0F2F4` | `110011900080000062C220244440000000` | `34A515F525C4C46142F715256461230212` |
| `027901` | `06808188B1F0F1` | `06819798A0C1F1` | `23FDF91D59088001024301010001030202` |
| `02A501` | `03808188` | `03819798` | `1661010141008081424301010001030202` |

## 6. Recognising the device

A node is a device of this kind if all of this is true:

- `8A` is `00006C` (Nichicon).
- `D6` contains an object of one of the classes `027D` (battery), `0279` (solar) or `02A5` (multiple input PCS).
- If its identification number is known already, `83` is the same.

`83` has 17 bytes. By the standard, the first is `FE`, the next three are the manufacturer code, and the other 13 are a unique value chosen by the manufacturer. It is used so that the device is still recognised after its IP or MAC address has changed. Whether it stays the same after a restart of the device is open (question 10 in chapter 12). How the network is searched is in [collector.md](collector.md#finding-the-device).

> `83` (identification number) and `8D` (serial number) identify one single device. Real values never belong in logs, test data or public documents.

## 7. Standard properties

This lists every property in the `9F` of the four objects. `F0` to `FF` are vendor specific and explained in chapter 8. The names follow the standard.

### 7.1 Node profile (`0EF001`)

| EPC | Name | Type | Observed | Meaning | Status |
|---|---|---|---|---|---|
| `80` | Operation status | 1 byte | `30` | Running (`31` is not running) | Standard |
| `82` | Version information | 4 bytes | `010E0100` | ECHONET Lite Ver. 1.14, only the specified message format | Standard |
| `83` | Identification number | 17 bytes | not published | See chapter 6 | Confirmed (suitable for recognising the device) |
| `88` | Fault status | 1 byte | `42` | No fault (`41` is a fault) | Standard |
| `8A` | Manufacturer code | 3 bytes | `00006C` | Nichicon | Confirmed |
| `9D` | Announcement property map | variable | chapter 5 | What is announced | Standard |
| `9E` | Set property map | variable | chapter 5 | What can be set: nothing in the node profile | Standard |
| `9F` | Get property map | variable | chapter 5 | What can be read | Confirmed |
| `D3` | Number of instances in the node | 3 bytes | `000003` | 3, without the node profile | Confirmed |
| `D4` | Number of classes in the node | uint16 | `0004` | 4, with the node profile | Confirmed |
| `D6` | Instance list S of the node | 1 + 3n bytes | `03027D0102790102A501` | 3: `027D01`, `027901`, `02A501` | Confirmed |
| `D7` | Class list S of the node | 1 + 2n bytes | `03027D027902A5` | 3: `027D`, `0279`, `02A5` | Confirmed |

### 7.2 Common to the device objects (`027D01`, `027901`, `02A501`)

All three objects have these 15 properties. Apart from the maps and what is not published, the observed values were the same in all of them.

| EPC | Name | Type | Observed | Meaning | Status |
|---|---|---|---|---|---|
| `80` | Operation status | 1 byte | `30` | On (`31` is off) | Standard |
| `81` | Installation location | 1 byte | `60` | Garden or perimeter, without a location number | Standard |
| `82` | Standard version information | 4 bytes | `00005101` | Release Q (`51`) rev. 1 | Standard |
| `83` | Identification number | 17 bytes | not published | Different from that of the node profile. Only that of the node profile is used to recognise the device | Confirmed |
| `86` | Manufacturer's fault code | 4 + n bytes | `0500006C4245303030` | 5 bytes, manufacturer code `00006C`, `BE000` in ASCII | Format: Standard. Meaning of `BE000`: Unknown |
| `88` | Fault status | 1 byte | `42` | No fault | Standard |
| `89` | Fault description | uint16 | `0000` | No fault | Standard |
| `8A` | Manufacturer code | 3 bytes | `00006C` | Nichicon | Confirmed |
| `8C` | Product code | 12 bytes of ASCII | `4553532D5436584731202020` | `ESS-T6XG1`, filled up with spaces | Confirmed |
| `8D` | Serial number | 12 bytes of ASCII | not published | Solar and PCS give the same number, which is the serial number of the system in the vendor's app. The battery gives 12 hyphens, which means none. Identifies one device, so handle it with care | Confirmed |
| `97` | Current time | hour, minute | `000C` | 00:12, the time of the reading | Confirmed |
| `98` | Current date | uint16, month, day | `07EA0C17` | 2026-12-23, the date of the reading | Confirmed |
| `9D` | Announcement property map | variable | chapter 5 | What is announced | Standard |
| `9E` | Set property map | variable | chapter 5 | What can be set | Standard |
| `9F` | Get property map | variable | chapter 5 | What can be read | Confirmed |

`86` has a value even without a fault. Do not take it alone for a fault: use `88`.

### 7.3 Battery (`027D01`)

In addition to 7.2:

| EPC | Name | Type | Unit | Observed | Meaning | Status |
|---|---|---|---|---|---|---|
| `A0` | AC effective capacity (charging) | uint32 | Wh (AC) | `0000386A` | 14,442 Wh | Standard |
| `A1` | AC effective capacity (discharging) | uint32 | Wh (AC) | `000032EA` | 13,034 Wh | Standard |
| `A2` | AC chargeable capacity | uint32 | Wh (AC) | `0000386A` | 14,442 Wh, the same as `A0` | Standard |
| `A3` | AC dischargeable capacity | uint32 | Wh (AC) | `000032EA` | 13,034 Wh, the same as `A1` | Standard |
| `A4` | AC energy that can still be charged | uint32 | Wh (AC) | `000025CC` | 9,676 Wh | Standard |
| `A5` | AC energy that can still be discharged | uint32 | Wh (AC) | `000010CD` | 4,301 Wh | Standard |
| `A8` | AC cumulative charged energy | uint32 | 0.001 kWh (AC) | `00004CE3` | 19.683 kWh | Confirmed (unit). About 5 % more than the integral of `D3` (9.3) |
| `A9` | AC cumulative discharged energy | uint32 | 0.001 kWh (AC) | `000040BB` | 16.571 kWh | Confirmed |
| `AA` | AC charge amount setting | uint32 | Wh (AC) | `00000000` | Not set | Standard |
| `AB` | AC discharge amount setting | uint32 | Wh (AC) | `00000000` | Not set | Standard |
| `C1` | Charging method | 1 byte | – | `01` | Charging at the highest power. Applies when `DA` is charging | Standard |
| `C2` | Discharging method | 1 byte | – | `01` | Discharging at the highest power. Applies when `DA` is discharging | Standard |
| `C8` | Minimum and maximum charging power | uint32 × 2 | W (AC) | `000000000000170C` | 0 to 5,900 W | Standard |
| `C9` | Minimum and maximum discharging power | uint32 × 2 | W (AC) | `000000000000170C` | 0 to 5,900 W | Standard |
| `CF` | Actual operating state | 1 byte | – | `43` | Discharging. All values are below | Confirmed (charging, discharging, standby) |
| `D0` | Rated energy | uint32 | Wh (DC) | `00003A70` | 14,960 Wh | Standard |
| `D2` | Rated voltage | uint16 | V | `00CB` | 203 V | Standard |
| `D3` | Momentary charging and discharging power | int32 | W (AC) | `FFFFFF18` | -232 W. Charging is positive, discharging negative | Confirmed. While charging, it appears to be a value of the DC side (9.3) |
| `D6` | Cumulative discharged energy | uint32 | 0.001 kWh (DC) | `00004423` | 17.443 kWh | Confirmed |
| `D8` | Cumulative charged energy | uint32 | 0.001 kWh | `0000490A` | 18.698 kWh | Confirmed |
| `DA` | Operation mode setting | 1 byte | – | `46` | Automatic. Does not tell green mode from selling mode (8.3) | Confirmed (automatic, charging) |
| `DB` | Grid connection | 1 byte | – | `02` | Connected, reverse power flow not possible | Standard |
| `DC` | Minimum and maximum charging power (independent operation) | uint32 × 2 | W (AC) | `000000000000170C` | 0 to 5,900 W | Standard |
| `DD` | Minimum and maximum discharging power (independent operation) | uint32 × 2 | W (AC) | `000000000000170C` | 0 to 5,900 W | Standard |
| `E2` | Remaining energy 1 | uint32 | Wh (DC) | `00001068` | 4,200 Wh. Does not fit `E4` (see below) | Standard |
| `E4` | Remaining energy 3 (charge) | uint8 | % | `22` | 34 % | Confirmed (equal to the app at 6 %) |
| `E5` | State of health | uint8 | % | `64` | 100 %, no deterioration | Standard |
| `E6` | Battery type | 1 byte | – | `04` | Lithium ion | Standard |
| `E7` | Charge amount setting 1 | uint32 | Wh (DC) | `3B9AC9FF` | 999,999,999, the upper end of the range (chapter 10) | Standard |
| `E8` | Discharge amount setting 1 | uint32 | Wh (DC) | `3B9AC9FF` | 999,999,999, the upper end of the range (chapter 10) | Standard |
| `EB` | Charging power setting | uint32 | W (AC) | `0000170C` | 5,900 W | Standard |
| `EC` | Discharging power setting | uint32 | W (AC) | `0000170C` | 5,900 W | Standard |
| `F0` | Operation mode | 1 byte | – | `02` | Green mode (8.3) | Confirmed |
| `F2` | Vendor specific | 1 byte | – | `00` | See 8.3 | Unknown |
| `F4` | Mode of automatic operation, and the times of every mode | 21 bytes | – | `000202010100053B06000032020100010101020032` | See 8.3 | Confirmed (except for the first and the third byte) |
| `F5` | Grid power, house power and more | int32 × 4 | W | `FFFFFFDF00000109000000007FFFFFFF` | -33, 265, 0, no data (8.1) | Confirmed (first two values, not while selling) |
| `F8` | Mode of automatic operation, and its times | 9 bytes | – | `020100010101020032` | See 8.3 | Confirmed |

`CF` and `DA` use the same codes. `DA` is what is set, `CF` what the battery does. Screens use `CF`.

| Code | Meaning | Code | Meaning | Code | Meaning |
|---|---|---|---|---|---|
| `40` | Other | `43` | Discharging | `46` | Automatic |
| `41` | Rapid charging | `44` | Standby | `48` | Restarting |
| `42` | Charging | `45` | Test | `49` | Recalculating the effective capacity |

**AC and DC counters.** `A8` and `A9` are defined as AC values. For `D8` and `D6` the standard recommends DC, but says that some devices use AC.

- `A9` ÷ `D6` and `D8` ÷ `A8` are both 0.950 here, and `A1` ÷ `A0` is 0.9025, which is 0.95 squared. So `D6` and `D8` are apparently DC values, and the AC values are converted from them with a fixed efficiency of 95 % (Inferred).
- A user of an ESS-T6 also describes `D8` and `D6` as DC, and `A8` and `A9` as AC (Reported).
- While discharging, `A9` agrees with the integral of `D3`, and `D6` was about 5 % larger (9.2). So `A9` can be taken as AC and `D6` as DC.
- While charging, `D8` agrees with the integral of `D3`, and `A8` was about 5 % larger (9.3). **So what agrees with `D3` is the AC counter `A9` when discharging, but the DC counter `D8` when charging.** The solar panels can charge the battery directly, so `A8` is probably `D8` converted to AC with an efficiency of 95 % (Inferred).

**Charge.** `A4` is 67 % of `A2`, and `A5` is 33 % of `A3`, which nearly fits the 34 % of `E4`. But the 4,200 Wh of `E2` are 28 % of `D0` and do not fit `E4`. What `E2` refers to is unknown. The standard also asks to use `E4` for a display in percent, and not to calculate it from the other values.

- Between about 9 % and 60 %, `A3` stayed at 13,034 Wh, and `A5` ÷ `A3` differed from `E4` by at most 3 points (Confirmed). Above 60 %, and compared with the energy shown on a display, this is not checked.
- When the battery was empty, `E4`, `E2` and `A5` were all 0, and `A4` was the same as `A2`. `D3` was 0 W and `CF` was `44` (standby) (Confirmed). `A5` = 0 tells that the battery is empty.

**Grid connection.** `DB` says that reverse power flow is not possible, while `D0` of the solar object and the PCS says that it is. That is no contradiction: `DB` says whether the battery itself may feed into the grid.

### 7.4 Solar (`027901`)

In addition to 7.2:

| EPC | Name | Type | Unit | Observed | Meaning | Status |
|---|---|---|---|---|---|---|
| `A0` | Output power control setting 1 | uint8 | % | `64` | 100 %, no restraint needed | Standard |
| `A2` | Control for purchase of surplus power, setting | 1 byte | – | `41` | Enabled (`42` is disabled) | Standard |
| `B0` | Output power control schedule | 4 bytes of date + uint8 × 96 | % | `FF` × 100 | No schedule, or not fetched | Standard |
| `B1` | Next access date and time | 7 bytes | – | `FFFFFFFFFFFFFF` | No schedule, or not fetched | Standard |
| `B2` | Control for purchase of surplus power, type | 1 byte | – | `41` | Enabled | Standard |
| `B3` | Output power change time | uint16 | s | `0258` | 600 s | Standard |
| `B4` | Upper clip setting | uint16 | W | `1A2C` | 6,700 W | Standard |
| `C0` | Operation power factor setting | uint8 | % | `5F` | 95 % | Standard |
| `C1` | FIT contract type | 1 byte | – | `41` | FIT (`42` is non-FIT, `43` not set) | Standard |
| `C2` | Self-consumption type | 1 byte | – | `41` | With self-consumption | Standard |
| `C3` | Capacity approved by equipment certification | uint16 | W | `1A2C` | 6,700 W | Standard |
| `D0` | Grid connection | 1 byte | – | `00` | Connected, reverse power flow possible. `01` is independent, `02` reverse power flow not possible, `03` unknown | Standard |
| `D1` | Output power restraint | 1 byte | – | `44` | No restraint. `41` to `43` are restraint, `45` is unknown | Standard |
| `E0` | Momentary generated power | uint16 | W | `0000` | 0 W. By day, 1,051 to 1,506 W were observed | Confirmed |
| `E1` | Cumulative generated energy | uint32 | 0.001 kWh | `0000387B` | 14.459 kWh | Confirmed |
| `E3` | Cumulative sold energy | uint32 | 0.001 kWh | `00000004` | 0.004 kWh, the same as the second value of the PCS `F6` | Standard |
| `E8` | Rated power (connected to the grid) | uint16 | W | `26AC` | 9,900 W | Standard |
| `F0` | Vendor specific | 4 bytes | – | `0100FFFF` | See 8.3 | Unknown |
| `F1` | Vendor specific | 4 bytes | – | `0AFFFFFF` | See 8.3 | Unknown |
| `F5` | Grid power, house power and more | int32 × 4 | W | `FFFFFFE000000104000000007FFFFFFF` | -32, 260, 0, no data (8.1) | Confirmed (first two values, not while selling) |

The standard treats power and energy of this class as AC values. On this device, `E0` was equal to "`D3` − PCS `E7`" in 488 of 500 readings (the others apparently differ because the objects are read one after the other), and `E1` grew by as much as "PCS `E3` + battery `D8`" (9.3). So they are the AC output of the PCS plus what was charged into the battery.

### 7.5 Multiple input PCS (`02A501`)

In addition to 7.2:

| EPC | Name | Type | Unit | Observed | Meaning | Status |
|---|---|---|---|---|---|---|
| `D0` | Grid connection | 1 byte | – | `00` | Connected, reverse power flow possible | Standard |
| `E0` | Cumulative energy (normal direction) | uint32 | 0.001 kWh (AC) | `000026AC` | 9.900 kWh, see below | Standard. Confirmed that it grows |
| `E3` | Cumulative energy (reverse direction) | uint32 | 0.001 kWh (AC) | `000050A2` | 20.642 kWh | Confirmed |
| `E7` | Momentary power | int32 | W (AC) | `FFFFFF1C` | -228 W. The normal direction is positive, the reverse one negative | Confirmed (reverse direction only) |
| `E8` | Connected devices | 1 + 3n bytes | – | `02027901027D01` | 2: `027901`, `027D01` | Confirmed |
| `F5` | Grid power, house power and more | int32 × 4 | W | `FFFFFFE000000104000000007FFFFFFF` | -32, 260, 0, no data (8.1) | Confirmed (first two values, not while selling) |
| `F6` | Cumulative bought and sold energy | uint32 × 8 | 0.001 kWh | `0005466200000004`, then `FF` × 24 | 345.698 kWh, 0.004 kWh, no data (8.2) | Bought: Confirmed. Sold: Reported |

**Directions.** The normal direction is from AC to DC, such as charging the battery from the grid. The reverse direction is from DC to AC, the output of generation and discharging. **This is what goes through the PCS, not what is bought and sold**: generated power that the house uses counts for the reverse direction too. For bought and sold energy, use `F6`.

**`E7`** agreed with `D3` of the battery while discharging at night. While generating and charging it agreed with "`D3` − generated power", and with "−(first + second value of `F5`)" in all 500 readings (9.3). A value in the normal direction, from the grid into the PCS, has not been observed.

**`E0` is not a constant.** At night it was `000026AC` (9900), the same number as the rated power `E8` of the solar object (9,900 W), which raised the suspicion that it is a constant. The next morning it was 9949, so that was a coincidence. The 49 Wh of that night are little and may be the standby power after the battery was empty (Inferred). When it grows is open (question 6 in chapter 12).

**Unit.** Somebody reported that `E0` and `E3` count in 1 kWh, but later withdrew that as a mistake. `E3` of this device grows in Wh (9.1), so both are taken as 0.001 kWh, as the standard says.

## 8. Vendor-specific properties (`F0` to `FF`)

The standard does not define them, and no public document of the manufacturer was found. A firmware update may change them, so check length and range before use.

### 8.1 `F5`: grid and house power

Four int32, 16 bytes. All three device objects have it, in the same format. The values in the tables above differ slightly because the objects were read one after the other.

| Offset | Meaning | Unit | Status |
|---|---|---|---|
| 0 | Grid power: buying is negative, selling positive | W | Confirmed for buying. By day, positive values of up to 6 W were seen, but no real selling. That selling is positive is Reported |
| 4 | House power | W | Confirmed. Also Reported for the ESS-T6Z1 |
| 8 | Always `0` in everything observed | – | Unknown |
| 12 | `7FFFFFFF`, no data | – | The same value is Reported for other models |

At night, this was true without a difference of even 1 W:

> house = generated + discharging − first value of `F5`

| `D3` | `F5` | Calculation |
|---|---|---|
| -236 | -31, 267, 0, no data | 0 + 236 + 31 = 267 |
| -213 | -31, 244, 0, no data | 0 + 213 + 31 = 244 |
| -232 | -33, 265, 0, no data | 0 + 232 + 33 = 265 |

For an ESS-T6Z1 it was reported that "house = bought + generated" was true by day while the battery was idle, and that the display of the device showed buying as well. Both together make the meaning of the first two values reliable.

**The third value is most likely not the power of the battery.** The report about the ESS-T6Z1 suspected that, because it was `0` in standby. On this device it was `0` while discharging and while charging too. Use `D3` for the battery.

**While the battery discharges, about 30 W are always bought.** In 1-minute averages of the night from 2026-12-24 to 25, the median was 32 W, and 80 % of the values were between 31 and 33 W, whatever the house used. The counter of bought energy agreed, with about 31 Wh an hour. While charging from the sun it was about 1 W. Presumably the device keeps this margin so that the battery never feeds the grid, which `DB` does not allow. The vendor's app rounds it to 0.0 kW.

### 8.2 `F6`: bought and sold energy

Eight uint32, 32 bytes. Only the PCS has it.

| Offset | Meaning | Unit | Status |
|---|---|---|---|
| 0 | Cumulative bought energy | 0.001 kWh | Confirmed (compared with the app in 9.4) |
| 4 | Cumulative sold energy | 0.001 kWh | Reported. Equal to `E3` of the solar object here (both are 4) |
| 8 to 28 | All `FFFFFFFF`, no data | – | Inferred |

Reports about other models:

- ESS-T5VPL (no battery, V2H): close to the totals on the vendor's site for members. Not reset at the end of a month. At night only the bought energy grew.
- ESS-T6 (with battery): apparently the counters of bought and sold energy. It is assumed that `F5` and `F6` are measured with the current sensors of the automatic transfer switch.
- ESS-T3 series: a program for integration treats them as the cumulative energy from and to the grid.

### 8.3 Operation modes, and the rest

The mode that is selected under 「運転設定」 in the vendor's app cannot be told from the standard `DA`. It is in vendor-specific properties of the battery.

| Mode | `F0` | `DA` | `CF` right after the change |
|---|---|---|---|
| 「売電モード」 (selling mode) | `01` | `46` automatic | `43` discharging |
| 「グリーンモード」 (green mode) | `02` | `46` automatic | `43` discharging |
| 「蓄電池充電」 (manual charging) | `03` | `42` charging | `44` standby, then `42` charging after about 4 seconds |

`F8` is the mode of automatic operation with its times for charging and discharging. A time is one byte for the hour and one for the minute, both binary.

| Offset | Content | Green mode | Selling mode |
|---|---|---|---|
| 0 | Mode, the same number as in `F0` | `02` | `01` |
| 1–2 | Charging starts | `0100` (01:00) | `0100` (01:00) |
| 3–4 | Charging stops | `0101` (01:01) | `053B` (05:59) |
| 5–6 | Discharging starts | `0102` (01:02) | `0600` (06:00) |
| 7–8 | Discharging stops | `0032` (00:50) | `0032` (00:50) |

`F4` has the times of both modes:

| Offset | Observed | Content | Status |
|---|---|---|---|
| 0 | `00` | – | Unknown |
| 1 | `02` or `01` | Mode of automatic operation | Confirmed |
| 2 | `02` | Number of the groups of times that follow | Inferred |
| 3–11 | `010100053B06000032` | Times of selling mode, in the format of `F8` | Confirmed |
| 12–20 | `020100010101020032` | Times of green mode, in the format of `F8` | Confirmed |

This was found out on 2026-12-23 from 22:33 to 22:34 by selecting green mode, selling mode, manual charging and green mode in the app, while all properties except for the ever changing measured values were read about every 2 seconds. Only `F0`, `F4`, `F8`, `DA` and `CF` changed. All four times of each mode are the factory settings on page 25 of the user manual.

- During manual charging, `F4` and `F8` still showed the last mode of automatic operation (selling mode). According to the manual, the device returns to it when charging is over.
- The AI mode needs a registration with the vendor's owners' club and has not been checked, nor have the two modes for external control. Treat any `F0` other than `01` to `03` as an unknown mode.
- `F0` is one of the announced properties, so a change of the mode could possibly be learned from a notification (not checked).
- `F4` and `F8` accept Set. This project does not write them.

The other vendor-specific properties are not used:

| EOJ | EPC | Observed | Known | Status |
|---|---|---|---|---|
| `027D01` | `F2` | `00` | Announced, accepts Set | Unknown |
| `027901` | `F0` | `0100FFFF` | Announced | Unknown |
| `027901` | `F1` | `0AFFFFFF` | Announced, accepts Set | Unknown |

## 9. Measurements

### 9.1 Unit of the counters

Change in the 75 seconds from 00:12:49 to 00:14:04. The battery discharged at about 235 W (about 4.9 Wh), and 31 to 33 W were bought (about 0.7 Wh).

| Counter | Start | End | Change | Expected |
|---|---|---|---|---|
| Battery `D6` (discharged) | 17443 | 17449 | 6 | about 4.9 |
| Battery `A9` (AC discharged) | 16571 | 16577 | 6 | about 4.9 |
| PCS `E3` (reverse direction) | 20642 | 20647 | 5 | about 4.9 |
| PCS `F6`, first value (bought) | 345698 | 345699 | 1 | about 0.7 |
| Battery `D8` and `A8`, solar `E1`, PCS `E0` | – | – | 0 | 0 |

All of this fits 1 Wh (0.001 kWh) for each count. The time was too short, and the steps are too coarse, to tell AC from DC or to see a difference of 5 %. The unit of the counters that did not grow is not confirmed by this measurement.

### 9.2 AC and DC while discharging

For 8 minutes from about 01:49 on 2026-12-23, with a reading about every 1.5 seconds. The battery discharged at 1,388 to 2,054 W, without any generation.

| Counter | Change | Divided by the integral of `D3` (190.7 Wh) |
|---|---|---|
| Battery `A9` (AC discharged) | 190 | 0.996 |
| PCS `E3` (reverse direction) | 191 | 1.001 |
| Battery `D6` (discharged) | 200 | 1.049 |

- `A9` and `E3` can be taken as AC, `D6` as DC. The steps of 1 Wh cause an error of about 0.5 %, much less than the difference of 5 %.
- The first value of `F6` (bought) grew by 5, which fits the integral of the first value of `F5`, 4.4 Wh, within the size of a step.
- "house = generated + discharging − first value of `F5`" was exactly true in every reading. The third value of `F5` stayed `0`, even while discharging at about 2 kW.

### 9.3 Generating and charging by day

500 readings in 12 minutes from 09:11 on 2026-12-23, one about every 1.4 seconds. `CF` was `42` (charging), 1,051 to 1,506 W were generated and 563 to 1,191 W charged, with hardly any exchange with the grid.

| Counter | Change | Compared with the integral of | Ratio |
|---|---|---|---|
| Solar `E1` (generated) | 257 | `E0`: 255.1 Wh | 1.008 |
| Battery `D8` (charged) | 194 | `D3`: 193.8 Wh | 1.001 |
| Battery `A8` (AC charged) | 204 | `D3`: 193.8 Wh | 1.053 |
| PCS `E3` (reverse direction) | 61 | −`E7`: 61.3 Wh | 0.996 |

- "house = generated − `D3` − first value of `F5`" was exactly true in 488 of the 500 readings. The others were off by at most 26 W, and by nearly 0 on average, apparently because values changed while the objects were read one after the other.
- The house used 61.7 Wh by the integral of the second value of `F5`. "generated + bought + discharged − sold − charged" gives 53 Wh with `A8` and 63 Wh with `D8`. "bought − sold + `E3` − `E0`", with the counters of the PCS, gives 61 Wh. **With `A8`, the consumption comes out too low by about 5 % of the charged energy.** Therefore it is calculated with the counters of the PCS ([data.md](data.md#energy)). `E3` also agrees with the integral during the 8 minutes of discharging (9.2).

### 9.4 Comparison with the vendor's app

**Present values.** The screen at 09:16 was compared with 15 readings of the same time. Rounded to 0.1 kW, every one of them agreed.

| Value | App | Readings |
|---|---|---|
| Generated | 1.2 kW | 1,197 to 1,220 W |
| Charging | 0.9 kW | 860 to 897 W |
| Grid | 0.0 kW | -3 to 1 W |
| Charge | 6 % | 6 % |

**History.** The hourly values from 0:00 to 9:00 were added up and compared with the change of the counters. There was no reading at exactly 0:00 and 9:00, so the counters were corrected with the power before and after.

| Value | Total in the app | Change of the counters, corrected |
|---|---|---|
| Generated | 1.1 kWh | 1.11 kWh (`E1`) |
| Charged | 0.6 kWh | 0.62 kWh (`A8`), 0.59 kWh (`D8`) |
| Discharged | 4.5 kWh | 4.47 kWh (`A9`), 4.71 kWh (`D6`) |
| Bought | 1.4 kWh | 1.46 kWh (`F6`) |
| Sold | 0.0 kWh | 0.001 kWh (`F6`) |

The app shows steps of 0.1 kWh, so its rounding errors add up. This comparison cannot tell whether the app shows AC or DC.

## 10. Values that mean "no data"

Decide for each property. A value must not be left out only because of its type.

| Value | Where | Meaning | Treat as |
|---|---|---|---|
| `7FFFFFFF` | `D3`, PCS `E7` (int32) | Above the range (Standard) | Missing |
| `80000000` | The same | Below the range (Standard) | Missing |
| `7FFFFFFF` | Fourth value of `F5` | No data (Inferred). Always this value | Missing, also if it appears at another place |
| `FFFF`, `FFFE` | Solar `E0` (uint16) | Above and below the range (Standard) | Missing |
| `FFFF` | Solar `B4`, `C3`, `E8` | Not set (Standard) | No value |
| `FFFFFFFF` | Each value of `C8`, `C9`, `DC`, `DD` | Above the range (Standard) | No value |
| `FFFFFFFF` | `F6` from the third value on | No data (Inferred) | Missing, also in the first two values |
| All `FF` | Solar `B0`, `B1` | There is no schedule, or it could not be fetched (Standard) | No value |
| `3B9AC9FF` | Battery `E7`, `E8` | Upper end of the range (999,999,999). For charging or discharging completely, the standard wants a value of at least the rated energy, so this probably means "no limit" (Inferred) | Do not show it as energy |
| `00000000` | Battery `AA`, `AB` | Not set (Standard) | No value |
| Values with `FFFF` or `FFFFFF` in them | Solar `F0`, `F1` | Perhaps unused parts (Inferred) | Do not interpret |

**Counters have no value for "no data" in the standard.** Their upper limit is `3B9AC9FF` (999,999.999 kWh), after which they start again from 0. A larger value is against the standard and is not used.

**Power of more than 100 kW in either direction is not used.** Neither a device of this class nor the grid connection of a house can reach it, so it is an unknown code, such as `7FFFFFFE`, or a changed format. This applies to `D3`, the PCS `E7` and the first two values of `F5`. It is a limit of this implementation, not of the standard.

No answer, PDC `00` and all of the values above are missing values. They are never 0.

## 11. Properties that accept Set

**This project never sends Set**, and the collector has no code for writing. This only records what the device declares in `9E`. None of it was tried.

| EOJ | EPC |
|---|---|
| `0EF001` | None |
| `027D01` | `81` location, `97` time, `98` date, `AA` AC charge amount, `AB` AC discharge amount, `C1` charging method, `C2` discharging method, `D7` reset of the cumulative discharged energy, `D9` reset of the cumulative charged energy, `DA` operation mode, `E7` charge amount 1, `E8` discharge amount 1, `EB` charging power, `EC` discharging power, `F2`, `F4`, `F8` |
| `027901` | `81` location, `97` time, `98` date, `A0` output power control setting 1, `C1` FIT contract type, `F1` |
| `02A501` | `81` location, `97` time, `98` date |

`D7` and `D9` can only be set and are not in `9F`. If another device in the network uses them, the counters return to 0. This is one reason why a [counter that goes down](data.md#energy) has to be handled.

## 12. Open questions

`tools/nichicon_el.py` reads the values: `dump` shows all properties, `watch` the main ones at regular intervals. It uses UDP 3610, so stop the collector first.

To compare with a display, note the screen of the ES-R8 or the app together with a reading of the same time. Momentary values fluctuate, so compare several times while the load is steady.

| # | Question | When | How to decide |
|---|---|---|---|
| 1 | Charge (`E4`) | High and medium charge | Compare with the percentage on the screen: is the difference at most 1 point? They agreed at 6 % |
| 2 | `F5` and `E7` while selling | A sunny day, while the screen shows selling | Is the first value of `F5` positive? Is the second one "generated − `D3` − first value"? Is `E7` the sum of the two with the opposite sign? |
| 3 | Third value of `F5` | Selling, standby | Look for a time when it is not `0`, and compare it with `D3`, `E0` and `E7`. It was always `0` while discharging and charging |
| 4 | Sold energy (`F6`) | One or more days with selling | Compare the difference between the values at 0:00 with the sold energy of the day on the screen or the site for members, and with the change of the solar `E3`. Check the bought energy over a long time in the same way |
| 5 | `D3`, `A8` and `D8` while charging from the grid | No generation, such as charging late at night | Which counter agrees with the integral of `D3`? Compare the bought energy in `F6` and the PCS `E0` as well |
| 6 | PCS `E0` | Battery empty, and charging from the grid | While `E7` is positive, does `E0` grow by its integral? The [consumption](data.md#energy) depends on it, so this comes first |
| 7 | Updates in standby | `CF` is `44`, by day and by night | Read every 5 seconds for some minutes: do `D3`, `E0`, `E1` and the PCS `E0`, `E3`, `E7` stand still while only `F5` and `F6` change? This is Reported for the ESS-T3 series. Check the update interval with one reading a second too. That `D3` is 0 W in standby is confirmed |
| 8 | Notifications (INF) | When charging, discharging and standby change | Listen on 3610: do notifications of `CF` and others arrive by multicast? |
| 9 | What `E2`, `A4` and `A5` refer to | A day on which the charge changes a lot | Record them with `E4`: are they proportional, or is the difference constant? `A5` is checked for an empty battery and from about 9 to 60 % (7.3) |
| 10 | Whether `83` stays the same | After a restart of the device | Is the value of the node profile the same as before? Do not record the value itself |
| 11 | Ratings and contract (`D0`, `C8`, solar `C1`, `C3`, `E8`) | Any time | Compare with the specification and the certificate of the installation |
| 12 | `BE000` in `86` | When the screen shows a fault or a notice | Does the value change, and does it correspond to the code on the screen? |
| 13 | Battery `F2`, solar `F0` and `F1` | When a setting such as the charging limit is changed on the ES-R8 or in the app | Compare the values before and after, and relate the changed bytes to the setting |
| 14 | `F0` in AI mode and under external control | When that mode is used | Record the value of `F0` |
| 15 | Values in a power cut (`DB`, `D0`, `F5`) | In a real power cut. Do not cause one | Does the grid connection become `01` (independent)? What is the first value of `F5`? 「現在」 and the history already show `01` of the PCS as 「自立運転」, which was only tried with the simulator |
| 16 | Solar `D1` during restraint | While the screen shows restraint | Which of `41` to `43` is it, and does it return to `44`? Record `E0` as well |
| 17 | Fault description (`89`) | When the screen shows a fault | Does `88` become `41`? In which object is `89` not 0, and does it correspond to the code on the screen? |

## 13. Sources

**Standard**

- [ECHONET Lite Specification Ver. 1.14, part 2, communication middleware](https://echonet.jp/wp/wp-content/uploads/pdf/General/Standard/ECHONET_lite_V1_14_jp/ECHONET-Lite_Ver.1.14%2802%29.pdf) (Japanese): port, frame, ESV, node profile (chapters 1 and 3, 4.2.3, 6.11.1)
- [APPENDIX: Detailed Requirements for ECHONET Device Objects, Release Q rev. 1](https://echonet.jp/wp/wp-content/uploads/pdf/General/Standard/Release/Release_Q/Appendix_Release_Q_rev1.pdf) (Japanese): common properties (chapter 2), solar (3.3.13), battery (3.3.17), multiple input PCS (3.3.40), format of the property maps (annex 1)
- [Machine Readable Appendix 1.3.2](https://github.com/sayurin/pyhems/tree/master/mra), as contained in sayurin/pyhems

**Manufacturer**

- [User manual of the ESS-T5 and T6 series](https://www.nichicon.co.jp/products/ess/pdf/t5t6_torisetsu.pdf) (Japanese): operation modes (pages 21 to 24), factory settings of their times (page 25)

**Reports and programs of other users**

- [sayurin/pyhems #65](https://github.com/sayurin/pyhems/pull/65): check of `F5` on an ESS-T6Z1
- [sayurin/pyhems #76](https://github.com/sayurin/pyhems/pull/76), [sayurin/hems_echonet_lite #129](https://github.com/sayurin/hems_echonet_lite/pull/129): definition of `F6` added
- [sayurin/hems_echonet_lite #127](https://github.com/sayurin/hems_echonet_lite/issues/127): `E0`, `E3` and `F6` on an ESS-T5VPL, withdrawal of the 1 kWh unit, and an overview of the properties by a user of an ESS-T6
- [mjoach/NichiconTribridPCS](https://github.com/mjoach/NichiconTribridPCS): integration of the ESS-T3 series, with a note on updates in standby

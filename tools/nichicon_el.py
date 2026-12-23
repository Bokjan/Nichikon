#!/usr/bin/env python3
"""Reads a Nichicon storage system over ECHONET Lite, to check its values by hand.

The collector only reads what it needs. This tool reads everything that the device offers, for the
open questions in docs/protocol.md. It needs Python 3.8 or later and nothing else.

It only sends Get (0x62) and has no function to write or control anything (Set).

  tools/nichicon_el.py find                 find the storage system and remember it
  tools/nichicon_el.py discover             list all ECHONET Lite devices in the network
  tools/nichicon_el.py probe 192.0.2.10     check one address, and common TCP ports if it is silent
  tools/nichicon_el.py dump                 read all properties, raw and decoded
  tools/nichicon_el.py watch -i 5           show the main values regularly, --csv records them

dump and watch find the device themselves unless an address is given. It is recognised by its
identification number (EPC 0x83), whatever its IP and MAC address are. UDP port 3610 must be free,
so the collector cannot run on the same computer at the same time.
"""
import argparse
import csv
import datetime
import ipaddress
import json
import os
import re
import socket
import struct
import subprocess
import sys
import time

PORT = 3610
MCAST = "224.0.23.0"
CONTROLLER = bytes.fromhex("05FF01")
NODE = bytes.fromhex("0EF001")
GET, GET_RES, GET_SNA = 0x62, 0x72, 0x52
NICHICON = bytes.fromhex("00006C")
ESS_CLASSES = {0x0279, 0x027D, 0x02A5}
# The device that was found last. Contains its real identification number, so it is not committed.
STATE = os.path.join(os.path.dirname(os.path.abspath(__file__)), ".nichicon_el.json")

CLASS = {
    0x0EF0: "Node", 0x0279: "Solar", 0x027D: "Battery", 0x027E: "EV charger",
    0x02A5: "PCS", 0x0287: "Distribution board", 0x0288: "Smart meter", 0x05FF: "Controller",
    0x0130: "Air conditioner", 0x026B: "Water heater",
}


# ---------- Decoding ----------
def uint(scale=1, unit="", digits=0):
    def f(b):
        v = int.from_bytes(b, "big")
        top = (1 << (8 * len(b))) - 1
        if len(b) >= 2 and v in (top, top - 1):
            return None, "(no data)"
        return round(v * scale, digits) if digits else v * scale, unit
    return f


def sint(scale=1, unit="", digits=0):
    def f(b):
        v = int.from_bytes(b, "big", signed=True)
        top = (1 << (8 * len(b) - 1)) - 1
        if v in (top, top - 1, -top - 1):
            return None, "(no data)"
        return round(v * scale, digits) if digits else v * scale, unit
    return f


def word(index, f):
    """Decodes one of the 4-byte values that make up a property."""
    start = 4 * index
    return lambda b: f(b[start:start + 4]) if len(b) >= start + 4 else (None, "(short)")


def enum(table):
    return lambda b: (table.get(b[0], "unknown (0x%02X)" % b[0]), "")


def text(b):
    return b.decode("ascii", "replace").strip("\x00 "), ""


def release(b):
    if len(b) == 4 and b[2] >= 0x41:
        return "%s.%d" % (chr(b[2]), b[3]), ""
    return "%d.%d" % (b[0], b[1]), ""


def schedule(b):
    if len(b) != 9:
        return b.hex().upper(), ""
    t = ["%02d:%02d" % (b[i], b[i + 1]) for i in range(1, 9, 2)]
    return "%s, charging %s-%s, discharging %s-%s" % (ESS_MODE(b[:1])[0], *t), ""


ONOFF = enum({0x30: "on", 0x31: "off"})
MODE = enum({0x40: "other", 0x41: "rapid charging", 0x42: "charging", 0x43: "discharging",
             0x44: "standby", 0x45: "test", 0x46: "automatic", 0x48: "restart",
             0x49: "recalculating capacity"})
GRID = enum({0: "grid (reverse flow allowed)", 1: "stand-alone",
             2: "grid (reverse flow not allowed)", 3: "unknown"})
ESS_MODE = enum({1: "selling mode", 2: "green mode", 3: "manual charging"})
W, SIGNED_W, WH = uint(1, "W"), sint(1, "W"), uint(0.001, "kWh", 3)

# Each property has one or more fields: name and decoder. See docs/protocol.md for the meaning.
POWER_FLOW = [("Grid power (+sell/-buy)", word(0, SIGNED_W)), ("House power", word(1, SIGNED_W)),
              ("Third value", word(2, SIGNED_W))]
COMMON = {
    0x80: [("Operation", ONOFF)],
    0x82: [("Release", release)],
    0x88: [("Fault", enum({0x41: "yes", 0x42: "no"}))],
    0x8A: [("Manufacturer", lambda b: (b.hex().upper(), ""))],
    0x8C: [("Product code", text)],
}
PROPS = {
    0x0279: {
        0xD0: [("Grid connection", GRID)],
        0xD1: [("Output restraint", enum({0x41: "yes (output control)", 0x42: "yes (other)",
                                          0x43: "yes (unknown reason)", 0x44: "no",
                                          0x45: "unknown"}))],
        0xE0: [("Generated power", W)],
        0xE1: [("Generated energy", WH)],
        0xE3: [("Sold energy", WH)],
        0xE8: [("Rated power (grid)", W)],
        0xE9: [("Rated power (stand-alone)", W)],
        0xF5: POWER_FLOW,
    },
    0x027D: {
        0xA0: [("Capacity, charging (AC)", WH)], 0xA1: [("Capacity, discharging (AC)", WH)],
        0xA2: [("Chargeable capacity (AC)", WH)], 0xA3: [("Dischargeable capacity (AC)", WH)],
        0xA4: [("Still chargeable (AC)", WH)], 0xA5: [("Still dischargeable (AC)", WH)],
        0xA8: [("Charged energy (AC)", WH)], 0xA9: [("Discharged energy (AC)", WH)],
        0xCF: [("State", MODE)], 0xDA: [("Mode setting", MODE)],
        0xD0: [("Rated energy", WH)],
        0xD3: [("Battery power (+charge/-discharge)", SIGNED_W)],
        0xD6: [("Discharged energy (DC)", WH)], 0xD8: [("Charged energy (DC)", WH)],
        0xDB: [("Grid connection", GRID)],
        0xE2: [("Remaining energy", WH)],
        0xE4: [("State of charge", uint(1, "%"))],
        0xE5: [("State of health", uint(1, "%"))],
        0xF0: [("Operation mode", ESS_MODE)],
        0xF5: POWER_FLOW,
        0xF8: [("Automatic operation", schedule)],
    },
    0x027E: {
        0xD3: [("Vehicle power (+charge/-discharge)", SIGNED_W)],
        0xD6: [("Discharged energy", WH)], 0xD8: [("Charged energy", WH)],
        0xDA: [("Mode setting", MODE)],
        0xE2: [("Remaining energy", WH)], 0xE4: [("State of charge", uint(1, "%"))],
    },
    0x02A5: {
        0xD0: [("Grid connection", GRID)],
        0xE0: [("Energy into the PCS (AC)", WH)],
        0xE3: [("Energy out of the PCS (AC)", WH)],
        0xE7: [("PCS power (+in/-out)", SIGNED_W)],
        0xF5: POWER_FLOW,
        0xF6: [("Bought energy", word(0, WH)), ("Sold energy", word(1, WH))],
    },
}
# What `watch` reads, with one request for each object.
WATCH = {
    0x027D: [0xCF, 0xE4, 0xD3, 0xA8, 0xA9, 0xD8, 0xD6],
    0x0279: [0xE0, 0xE1],
    0x02A5: [0xE7, 0xE0, 0xE3, 0xF5, 0xF6],
    0x027E: [0xE4, 0xD3],
}


def class_of(eoj):
    return eoj[0] << 8 | eoj[1]


def fields(eoj, epc):
    return PROPS.get(class_of(eoj), {}).get(epc) or COMMON.get(epc) or []


def decode(eoj, epc, edt):
    """Returns a list of (name, value, unit), which is empty for an unknown property."""
    result = []
    for name, f in fields(eoj, epc):
        try:
            result.append((name,) + f(edt))
        except Exception:
            result.append((name, None, "(cannot be decoded)"))
    return result


def show(name, value, unit):
    return "%s: %s %s" % (name, "-" if value is None else value, unit)


def eoj_name(eoj):
    return "%s %s" % (eoj.hex().upper(), CLASS.get(class_of(eoj), "other"))


def property_map(b):
    n, body = b[0], b[1:]
    if n < 16:
        return sorted(body[:n])
    return sorted(0x80 + bit * 16 + i for i, x in enumerate(body[:16])
                  for bit in range(8) if x >> bit & 1)


# ---------- Messages ----------
def build(tid, deoj, epcs):
    return (struct.pack(">BBH", 0x10, 0x81, tid) + CONTROLLER + deoj
            + bytes([GET, len(epcs)]) + b"".join(bytes([e, 0]) for e in epcs))


def parse(d):
    if len(d) < 12 or d[:2] != b"\x10\x81":
        return None
    props, i = {}, 12
    for _ in range(d[11]):
        if i + 2 > len(d) or i + 2 + d[i + 1] > len(d):
            return None
        props[d[i]] = d[i + 2:i + 2 + d[i + 1]]
        i += 2 + d[i + 1]
    return {"tid": d[2] << 8 | d[3], "seoj": d[4:7], "esv": d[10], "props": props}


class Client:
    def __init__(self, timeout=3.0, local=None):
        self.timeout, self.tid = timeout, int(time.time()) & 0x7FFF
        self.s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        try:
            # The device sends every answer to port 3610, wherever the request came from.
            self.s.bind((local or "", PORT))
        except OSError as e:
            sys.exit("Cannot use UDP port 3610 (%s).\nStop other ECHONET Lite programs first, "
                     "such as the collector or Home Assistant." % e)

    def _next(self):
        self.tid = self.tid % 0xFFFF + 1
        return self.tid

    def get(self, ip, deoj, epcs, tries=2):
        """Returns {epc: edt} without what the device refuses, or None if it does not answer."""
        for _ in range(tries):
            tid = self._next()
            try:
                self.s.sendto(build(tid, deoj, epcs), (ip, PORT))
            except OSError:
                # macOS reports "No route to host" for a device that is offline.
                time.sleep(0.2)
                continue
            end = time.monotonic() + self.timeout
            while True:
                left = end - time.monotonic()
                if left <= 0:
                    break
                self.s.settimeout(left)
                try:
                    d, a = self.s.recvfrom(4096)
                except socket.timeout:
                    break
                except OSError:
                    continue
                m = parse(d)
                if (m and a[0] == ip and m["tid"] == tid and m["seoj"] == deoj
                        and m["esv"] in (GET_RES, GET_SNA)):
                    return {k: v for k, v in m["props"].items() if v}
        return None

    def instances(self, ip):
        r = self.get(ip, NODE, [0xD6])
        return None if r is None else instance_list(r)

    def discover(self, me, hosts=(), done=lambda found: False):
        """Asks by multicast, then each of `hosts`, until done(found). Returns {ip: props}."""
        found, tid = {}, self._next()
        pkt = build(tid, NODE, [0xD6, 0x8A, 0x83])

        def collect(sec):
            end = time.monotonic() + sec
            while time.monotonic() < end and not done(found):
                self.s.settimeout(max(0.01, end - time.monotonic()))
                try:
                    d, a = self.s.recvfrom(4096)
                except OSError:
                    continue
                m = parse(d)
                if m and m["tid"] == tid and m["esv"] in (GET_RES, GET_SNA) and a[0] != me:
                    found[a[0]] = m["props"]

        self.s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_TTL, 1)
        self.s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_IF, socket.inet_aton(me))
        for _ in range(2):
            if done(found):
                return found
            try:
                self.s.sendto(pkt, (MCAST, PORT))
            except OSError as e:
                print("Cannot send multicast:", e, file=sys.stderr)
            collect(2)
        # Wi-Fi routers often drop multicast.
        hosts = [ip for ip in hosts if ip != me and ip not in found]
        if hosts and not done(found):
            for ip in hosts:
                try:
                    self.s.sendto(pkt, (ip, PORT))
                except OSError:
                    pass
                time.sleep(0.005)
            collect(3)
        return found


def instance_list(props):
    b = props.get(0xD6) or b"\0"
    return [b[1 + 3 * i:4 + 3 * i] for i in range(b[0]) if len(b) >= 4 + 3 * i]


# ---------- Discovery ----------
def my_ip(target=MCAST):
    # On macOS, a VPN that takes over the default route does not have this one. Where that is not
    # so, --local helps.
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    try:
        s.connect((target, 9))      # only looks up the route, sends nothing
        return s.getsockname()[0]
    except OSError:
        sys.exit("No usable network interface. Is this computer in the home network?")
    finally:
        s.close()


def neighbours():
    """Addresses that the system knows already."""
    try:
        out = subprocess.run(["arp", "-an"], capture_output=True, text=True, timeout=5).stdout
    except (OSError, subprocess.SubprocessError):
        return []
    ips = re.findall(r"\((\d+\.\d+\.\d+\.\d+)\) at [0-9a-fA-F]+:", out)
    return [ip for ip in ips if ipaddress.ip_address(ip).is_private]


def sweep_hosts(*ips):
    """Known neighbours, and the /24 around each of the given addresses."""
    hosts = neighbours()
    for ip in filter(None, ips):
        hosts += map(str, ipaddress.ip_network(ip + "/24", strict=False).hosts())
    return list(dict.fromkeys(hosts))


def load_state():
    try:
        with open(STATE, encoding="utf-8") as f:
            s = json.load(f)
        ipaddress.IPv4Address(s["ip"])
        return {"id": str(s["id"]), "ip": s["ip"]}
    except (OSError, ValueError, KeyError, TypeError):
        return {}


def save_state(uid, ip):
    try:
        with open(STATE + ".tmp", "w", encoding="utf-8") as f:
            json.dump({"id": uid, "ip": ip}, f)
        os.replace(STATE + ".tmp", STATE)
    except OSError as e:
        print("Cannot remember the device:", e, file=sys.stderr)


def is_ess(props):
    return props.get(0x8A) == NICHICON and any(
        class_of(e) in ESS_CLASSES for e in instance_list(props))


def uid_of(props):
    return (props.get(0x83) or b"").hex()


def locate(c, local=None, sweep=True):
    """Returns (ip, explanation). Tries the last address, multicast, then single addresses."""
    old = load_state()
    if old:
        # The address may belong to another device by now.
        r = c.get(old["ip"], NODE, [0x83], tries=1)
        if r and uid_of(r) == old["id"]:
            return old["ip"], "same address as before"
    me = local or my_ip()

    def ess(found):
        return {ip: p for ip, p in found.items()
                if is_ess(p) and (not old or uid_of(p) == old["id"])}

    # The first time, search to the end: there may be several.
    found = c.discover(me, sweep_hosts(old.get("ip"), me) if sweep else (),
                       ess if old else lambda found: False)
    hits = ess(found)
    # One device can have two addresses.
    if len({uid_of(p) for p in hits.values()}) > 1:
        return None, "There are several storage systems (%s). Give an address." % ", ".join(hits)
    if not hits:
        others = [ip for ip, p in found.items() if is_ess(p)]
        if others:
            return None, ("%s is not the device that was found before.\n"
                          "If it has been replaced, delete %s and try again."
                          % (", ".join(others), STATE))
        return None, NO_REPLY
    ip, p = next(iter(hits.items()))
    if uid_of(p):
        save_state(uid_of(p), ip)
    if old and old["ip"] != ip:
        return ip, "moved from %s to %s" % (old["ip"], ip)
    return ip, "newly found"


def target(c, a):
    if a.ip:
        return a.ip
    ip, why = locate(c, a.local)
    if not ip:
        sys.exit(why)
    print("Storage system: %s (%s)" % (ip, why))
    return ip


# ---------- Commands ----------
NO_REPLY = """No ECHONET Lite answer. Please check:
  1. the address: the screen of the ES-R8 shows its own
  2. that this computer is in the same network: no guest Wi-Fi, no client isolation, no VPN
  3. on macOS: System Settings > Privacy & Security > Local Network, for the terminal in use
  4. that no firewall blocks inbound UDP 3610"""


def cmd_discover(c, a):
    me = a.local or my_ip()
    if a.net:
        net = ipaddress.ip_network(a.net, strict=False)
        if net.num_addresses > 1024:
            sys.exit("This network is too large. Use --net with a /22 or smaller.")
        hosts = list(map(str, net.hosts()))
    else:
        hosts = sweep_hosts(me)
    print("From %s: multicast, then %d addresses ..." % (me, len(hosts)))
    found = c.discover(me, hosts)
    if not found:
        print(NO_REPLY)
    for ip, p in sorted(found.items(), key=lambda x: socket.inet_aton(x[0])):
        print("\n%s  manufacturer %s" % (ip, p.get(0x8A, b"").hex().upper() or "?"))
        for e in instance_list(p):
            print("   ", eoj_name(e))


def cmd_find(c, a):
    target(c, a)


def cmd_probe(c, a):
    inst = c.instances(a.ip)
    if inst is not None:
        print("%s speaks ECHONET Lite and has:" % a.ip)
        for e in inst:
            print("   ", eoj_name(e))
        return
    print(NO_REPLY)
    print("\nCommon TCP ports:")
    opened = 0
    for p in (22, 23, 80, 443, 502, 1883, 3610, 5000, 8000, 8080, 8443, 8883, 8888):
        try:
            socket.create_connection((a.ip, p), 0.8).close()
            print("    %d open" % p)
            opened += 1
        except OSError:
            pass
    if not opened:
        print("    none is open")


def need(c, ip):
    inst = c.instances(ip)
    if inst is None:
        sys.exit(NO_REPLY)
    return inst


def cmd_dump(c, a):
    ip = target(c, a)
    for eoj in [NODE] + need(c, ip):
        print("\n=== %s ===" % eoj_name(eoj))
        m = (c.get(ip, eoj, [0x9F]) or {}).get(0x9F)
        if not m:
            print("  no list of properties")
            continue
        for epc in property_map(m):
            if epc in (0x9D, 0x9E, 0x9F):
                continue
            # Hidden by default, so that the output can be shown to others.
            if epc in (0x83, 0x8D) and not a.show_ids:
                print("  %02X  (identification or serial number, hidden)" % epc)
                continue
            r = c.get(ip, eoj, [epc])
            if not r or epc not in r:
                print("  %02X  %s" % (epc, "no answer" if r is None else "refused"))
                continue
            shown = "; ".join(show(*field) for field in decode(eoj, epc, r[epc]))
            print("  %02X  %-24s %s" % (epc, r[epc].hex().upper(), shown))


def cmd_watch(c, a):
    ip = target(c, a)
    # Only what the device says it can give.
    plan = []
    for eoj in need(c, ip):
        m = (c.get(ip, eoj, [0x9F]) or {}).get(0x9F)
        readable = property_map(m) if m else []
        epcs = [epc for epc in WATCH.get(class_of(eoj), []) if epc in readable]
        if epcs:
            plan.append((eoj, epcs))
    if not plan:
        sys.exit("The device answers but has none of the main values. Try dump.")
    heads = ["%s %d: %s" % (CLASS[class_of(eoj)], eoj[2], name)
             for eoj, epcs in plan for epc in epcs for name, _ in fields(eoj, epc)]
    out = None
    if a.csv:
        new = not os.path.exists(a.csv) or os.path.getsize(a.csv) == 0
        out = open(a.csv, "a", newline="", encoding="utf-8")
        w = csv.writer(out)
        if new:
            w.writerow(["Time"] + heads)
    n = lost = 0
    try:
        while True:
            now = datetime.datetime.now().astimezone().isoformat(timespec="seconds")
            answers = read_all(c, ip, plan)
            if not any(answers) and not a.ip:
                # Probably it has a new address. While it is away for long, sweep less often.
                new, why = locate(c, a.local, sweep=lost % 10 == 0)
                if new:
                    print("Found again: %s (%s)" % (new, why))
                    ip = new
                    answers = read_all(c, ip, plan)
            values = []
            for (eoj, epcs), answer in zip(plan, answers):
                for epc in epcs:
                    if epc in answer:
                        values += decode(eoj, epc, answer[epc])
                    else:
                        values += [(name, None, "(no answer)") for name, _ in fields(eoj, epc)]
            print("\n[%s]" % now)
            for head, (_, value, unit) in zip(heads, values):
                print("  " + show(head, value, unit))
            if out:
                w.writerow([now] + ["" if value is None else value for _, value, _ in values])
                out.flush()
            lost = 0 if any(answers) else lost + 1
            n += 1
            if a.count and n >= a.count:
                break
            time.sleep(a.interval)
    except KeyboardInterrupt:
        print()
    finally:
        if out:
            out.close()


def read_all(c, ip, plan):
    """One answer for each object. After the first silence, the others are not asked."""
    answers = []
    for eoj, epcs in plan:
        silent = bool(answers) and not answers[-1]
        answers.append({} if silent else c.get(ip, eoj, epcs) or {})
    return answers


def main():
    p = argparse.ArgumentParser(description=__doc__,
                                formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--local", help="own address, if there are several networks or a VPN")
    sub = p.add_subparsers(dest="cmd", required=True)
    q = sub.add_parser("discover")
    q.add_argument("--net", help="network to search, such as 192.0.2.0/24")
    q = sub.add_parser("find")
    q.set_defaults(ip=None)
    q = sub.add_parser("probe")
    q.add_argument("ip")
    q = sub.add_parser("dump")
    q.add_argument("ip", nargs="?", help="found automatically if left out")
    q.add_argument("--show-ids", action="store_true", help="show identification and serial numbers")
    q = sub.add_parser("watch")
    q.add_argument("ip", nargs="?", help="found automatically if left out")
    q.add_argument("-i", "--interval", type=float, default=30,
                   help="seconds between readings, 30 by default")
    q.add_argument("-n", "--count", type=int, default=0,
                   help="number of readings, endless by default")
    q.add_argument("--csv", help="append the values to this file")
    a = p.parse_args()
    if getattr(a, "interval", 30) < 1:
        p.error("the interval must be at least 1 second, to spare the device")
    globals()["cmd_" + a.cmd](Client(local=a.local), a)


if __name__ == "__main__":
    main()

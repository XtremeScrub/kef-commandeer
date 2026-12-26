#!/usr/bin/env python3
"""Flash a (valid) bCoD image through the KEF LSX bootloader via pure HTTP.

Flow (all observed on the stock web UI JS):
  app -> POST /goform/aformHandlerSetNetFwUpdate readyStatus=0  -> BSL (bl_index.asp)
  upload multipart /goform/aformNetFwUpdateHandler (appFirmware)
  poll  POST /goform/aformNetFwHandler  pollStatus=2  -> kind 2 verdict (1000=busy, 0/1=ok, 2..5=invalid)
  confirm -> POST pollStatus=3
  monitor -> POST pollStatus=4 -> kind 4: data [flashStatus(0..3: 0 idle,1 erasing,2 burning,3 finished), progress]
  device reboots (possibly into the 'servicing' state: only :80 until a mains cycle).

Usage: bsl_flash.py <fw> [--plug-cycle]
"""
import json
import subprocess
import sys
import time

HOST = "192.168.1.101"
PLUG = "192.168.1.118"
WIZ = "/opt/data/venvs/kef-re/bin/python"
WIZ_CTRL = "/opt/data/smarthome/wiz_ctrl.py"


def log(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)


def curl(args, timeout=30):
    r = subprocess.run(["curl", "-s", "--max-time", str(timeout), *args], capture_output=True)
    return r.stdout.decode("utf-8", "replace")


def http_state():
    r = subprocess.run(
        ["curl", "-s", "-o", "/dev/null", "-w", "%{http_code} %{redirect_url}", "--max-time", "3", f"http://{HOST}/"],
        capture_output=True,
    )
    s = r.stdout.decode().strip()
    if "bl_index" in s:
        return "bl"
    if s.startswith("302") and "index.asp" in s:
        return "app"
    return "down"


def wait_state(pred, timeout=120, step=1.0):
    t0 = time.time()
    while time.time() - t0 < timeout:
        st = http_state()
        if pred(st):
            return True
        time.sleep(step)
    return False


def poll(mode):
    return curl(["-X", "POST", "-d", f"pollStatus={mode}", f"http://{HOST}/goform/aformNetFwHandler"], 8)


def parse(raw):
    if "qwhgpstgriz" not in raw:
        return None
    parts = raw.strip().split("qwhgpstgriz")
    if len(parts) < 5:
        return None
    try:
        kind = int(parts[2])
    except ValueError:
        return None
    data = parts[3].split("zirgtspghwq")
    return {"kind": kind, "data": data[:4]}


def plug(state):
    subprocess.run([WIZ, WIZ_CTRL, "set", PLUG, json.dumps({"state": state})], capture_output=True, timeout=20)


def main():
    fw = sys.argv[1]
    do_cycle = "--plug-cycle" in sys.argv
    if http_state() != "app":
        log("not in app; waiting 60 s for app state")
        wait_state(lambda s: s == "app", 60)

    # 1) enter BSL
    curl(["-X", "POST", "-d", "readyStatus=0", f"http://{HOST}/goform/aformHandlerSetNetFwUpdate"], 10)
    if not wait_state(lambda s: s == "bl", 40):
        log("FAILED: BSL not reached")
        return 1
    log("BSL reached")

    # 2) upload
    log("uploading", fw)
    curl(["-F", f"appFirmware=@{fw}", "-F", "uploadFile=Start", f"http://{HOST}/goform/aformNetFwUpdateHandler"], 180)

    # 3) verdict
    verdict = None
    for i in range(100):
        time.sleep(2)
        v = parse(poll(2))
        if v and v["kind"] == 2 and v["data"]:
            try:
                resp = int(v["data"][0])
            except ValueError:
                continue
            if resp == 1000:
                continue
            verdict = (resp, v["data"])
            break
    log("verdict:", verdict)
    if not verdict or verdict[0] not in (0, 1):
        log("FAILED: validation refused", verdict)
        return 1

    # 4) confirm -> flash
    curl(["-X", "POST", "-d", "pollStatus=3", f"http://{HOST}/goform/aformNetFwHandler"], 8)
    log("confirmed, flashing...")
    last = None
    t0 = time.time()
    while time.time() - t0 < 420:
        time.sleep(2)
        v = parse(poll(4))
        if v and v["kind"] == 4 and len(v["data"]) > 1:
            st, prog = v["data"][0], v["data"][1]
            if (st, prog) != last:
                log("flash:", st, prog)
                last = (st, prog)
            if st == "3":
                log("flash finished")
                break
        # device went away = reboot (done)
        if http_state() == "down":
            log("device down (reboot)")
            break

    # 5) wait for app page back (may be servicing state, only :80)
    ok = wait_state(lambda s: s == "app", 120)
    log("app web UI back:", ok, "state:", http_state())
    if do_cycle:
        log("plug cycle ...")
        plug(False)
        time.sleep(18)
        plug(True)
        time.sleep(2)
        ok = wait_state(lambda s: s == "app", 120)
        log("after cycle app back:", ok)
    return 0


if __name__ == "__main__":
    sys.exit(main())

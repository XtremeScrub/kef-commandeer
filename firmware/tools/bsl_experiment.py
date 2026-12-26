#!/usr/bin/env python3
"""BSL validation experiments for the KEF LSX (pure HTTP, exits BSL via the WiZ plug).

Per candidate image:
  1. make sure the speaker is in the app (else power-cycle the plug)
  2. enter BSL: POST /goform/aformHandlerSetNetFwUpdate  readyStatus=0
  3. upload the image: multipart POST /goform/aformNetFwUpdateHandler (appFirmware)
  4. read the BSL verdict: POST /goform/aformNetFwHandler  pollStatus=1 / 2
       response token 2 = kind (1=progress, 2=verdict), then data split on 'zirgtspghwq'
       verdict resp: 0/1 = accepted (shows confirm dialog), 2 = invalid for this player,
                     3..5 = invalid
  5. exit BSL: WiZ plug off -> wait -> on -> wait for the app to come back
Results appended to a JSON file.

Usage: bsl_experiment.py out.json label=fwfile [label=fwfile ...]
"""
import json
import socket
import subprocess
import sys
import time

HOST = "192.168.1.101"
PLUG = "192.168.1.118"
WIZ = "/opt/data/venvs/kef-re/bin/python"
WIZ_CTRL = "/opt/data/smarthome/wiz_ctrl.py"


def log(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)


def curl(args, timeout=20):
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


def wait_state(target, timeout=90):
    t0 = time.time()
    while time.time() - t0 < timeout:
        if http_state() == target:
            return True
        time.sleep(1.0)
    return False


def plug(state):
    subprocess.run(
        [WIZ, WIZ_CTRL, "set", PLUG, json.dumps({"state": state})], capture_output=True, timeout=20
    )


def power_cycle():
    plug(False)
    time.sleep(18)
    plug(True)


def poll(mode):
    return curl(["-X", "POST", "-d", f"pollStatus={mode}", f"http://{HOST}/goform/aformNetFwHandler"], 8)


def parse_verdict(raw):
    """Return dict(kind, resp, cur, new) or None."""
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
    out = {"kind": kind, "data": data[:4]}
    if kind == 2 and data:
        try:
            out["resp"] = int(data[0])
        except ValueError:
            pass
        if len(data) > 1:
            out["cur"] = data[1]
        if len(data) > 2:
            out["new"] = data[2]
    return out


def run_variant(label, fw):
    rec = {"label": label, "file": fw, "t": time.strftime("%H:%M:%S")}
    if http_state() != "app":
        log(label, "not in app -> power cycle first")
        power_cycle()
        wait_state("app", 120)
    if http_state() != "app":
        rec["error"] = "could not get app state"
        return rec

    # enter BSL
    curl(["-X", "POST", "-d", "readyStatus=0", f"http://{HOST}/goform/aformHandlerSetNetFwUpdate"], 10)
    ok = wait_state("bl", 40)
    rec["bsl_entered"] = ok
    if not ok:
        rec["error"] = "no BSL state after readyStatus=0"
        return rec

    # upload
    t0 = time.time()
    up = curl(["-F", f"appFirmware=@{fw}", "-F", "uploadFile=Start", f"http://{HOST}/goform/aformNetFwUpdateHandler"], 180)
    rec["upload_secs"] = round(time.time() - t0, 1)
    rec["upload_resp_head"] = up[:120]

    # verdict: poll 2 (verdict) until it stops saying 1000 ("still busy"), retry for up to ~200 s
    verdict = None
    for i in range(100):
        time.sleep(2)
        v = parse_verdict(poll(2))
        if v and v.get("kind") == 2 and "resp" in v:
            if v["resp"] == 1000:  # "wait, poll again" per the web UI JS
                if i % 5 == 0:
                    log(label, "busy (1000)")
                continue
            verdict = v
            break
        p = parse_verdict(poll(1))
        if p and p.get("kind") == 1 and i % 5 == 0:
            log(label, "progress", p["data"])
    rec["verdict"] = verdict

    # exit: power cycle back to app
    power_cycle()
    back = wait_state("app", 120)
    rec["app_back"] = back
    log(label, "verdict", verdict, "app_back", back)
    return rec


def main():
    out = sys.argv[1]
    pairs = [a.split("=", 1) for a in sys.argv[2:]]
    results = []
    for label, fw in pairs:
        try:
            rec = run_variant(label, fw)
        except Exception as e:  # noqa: BLE001
            rec = {"label": label, "file": fw, "error": repr(e)}
            log(label, "EXC", e)
            power_cycle()
            wait_state("app", 120)
        results.append(rec)
        with open(out, "w") as f:
            json.dump(results, f, indent=1)
    log("DONE", out)


if __name__ == "__main__":
    main()

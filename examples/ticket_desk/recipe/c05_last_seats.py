#!/usr/bin/env python3
"""C05 — the last seats, asked for at once.

Starts `soma serve` on the desk, sends forty reservations of one seat from
forty clients at the same time, then the same command from ten clients, and
checks what the law says must hold on the state that was committed:

  - exactly twenty are reserved, the others are refused (kind SoldOut);
  - no seat is left, and none was given twice;
  - a command sent ten times takes effect once.

    python3 recipe/c05_last_seats.py [--soma PATH] [--port N]
"""
import argparse, concurrent.futures, json, os, shutil, subprocess, sys, tempfile, time, urllib.error, urllib.request

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--soma", default="soma")
    ap.add_argument("--port", type=int, default=18480)
    args = ap.parse_args()
    soma = os.path.abspath(args.soma) if os.sep in args.soma else args.soma
    work = tempfile.mkdtemp(prefix="soma_desk_")
    shutil.copytree(HERE, os.path.join(work, "desk"), ignore=shutil.ignore_patterns(".soma_*", "recipe"))
    base = f"http://127.0.0.1:{args.port}"
    server = subprocess.Popen([soma, "serve", "app.cell", "-p", str(args.port)], cwd=os.path.join(work, "desk"),
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def post(path):
        try:
            r = urllib.request.urlopen(urllib.request.Request(base + path, method="POST"), timeout=60)
            return r.status, json.loads(r.read())
        except urllib.error.HTTPError as e:
            return e.code, json.loads(e.read())

    def available():
        return json.loads(urllib.request.urlopen(base + "/available", timeout=60).read())["result"]

    try:
        for _ in range(100):
            try:
                available(); break
            except Exception:
                time.sleep(0.1)
        failures = []
        with concurrent.futures.ThreadPoolExecutor(40) as ex:
            res = list(ex.map(lambda i: post(f"/reserve/c{i}/1"), range(40)))
        ok = [r for r in res if r[0] == 200]
        refused = [r for r in res if r[0] != 200]
        if len(ok) != 20: failures.append(f"{len(ok)} reservations accepted, expected 20")
        if any(r[1].get("kind") != "SoldOut" for r in refused): failures.append(f"a refusal is not SoldOut: {refused[:2]}")
        if available() != 0: failures.append(f"{available()} seats left, expected 0")
        winner = next(i for i, r in enumerate(res) if r[0] == 200)
        post(f"/cancel/c{winner}")
        if available() != 1: failures.append(f"{available()} seats after one cancellation, expected 1")
        with concurrent.futures.ThreadPoolExecutor(10) as ex:
            same = list(ex.map(lambda _: post("/reserve/again/1"), range(10)))
        effective = [r for r in same if r[0] == 200 and r[1].get("replayed") is False]
        if len(effective) != 1 or any(r[0] != 200 for r in same): failures.append(f"the same command took effect {len(effective)} time(s)")
        if available() != 0: failures.append(f"{available()} seats left after the repeated command, expected 0")
        print(f"C05  40 clients for the last seats: {len(ok)} reserved, {len(refused)} refused (SoldOut); "
              f"the same command from 10 clients: {len(effective)} effect; seats left: {available()}")
        for f in failures: print("FAIL", f)
        return 1 if failures else 0
    finally:
        server.terminate()
        try: server.wait(timeout=5)
        except Exception: server.kill()
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())

"""Uses the real brain the way the app does, and says whether it lived.

    session.py --brain <iris-brain> --models <dir with the .gguf> [--model tiny] [--gpu on|off]
               [--picker on|off|force] [--steps fix,concise,concise!,fix2] [--pause 3] [--warm 60]
               [--env K=V ...]

Starts one brain, sends what the app sends (configure, load, each tone's prewarm, then the checks in
turn on the same sentence), waits for each answer and watches for the helper ending. The first check
passing says little: the second is the first to use saved tones, on-card checkpoints and drafts.
A step is a tone, then the sentence (nothing or 2), then ! for "Try again" (which picks at random).
--picker force has llama.cpp pick the words as it does on a graphics card, on the processor too: the
crash of 0.9.12 to 0.15.1 (one Fix worked, the next tone ended the helper) shows without a card.
A check cuts off the tones being warmed up, so checks sent back to back never meet a finished one:
--warm waits up to that many seconds for the second step's tone, and fails if the step didn't use it.
Prints one line a step and a JSON summary; exit 0 only when every check was answered.
"""
import argparse, json, os, queue, re, shutil, signal, subprocess, sys, tempfile, threading, time

ap = argparse.ArgumentParser()
ap.add_argument("--brain", required=True)
ap.add_argument("--models", required=True)
ap.add_argument("--model", default="tiny")
ap.add_argument("--gpu", choices=["on", "off"], default="on")
ap.add_argument("--picker", choices=["on", "off", "force"], default="on")
ap.add_argument("--steps", default="fix,concise,concise!,clearer,fix2")
ap.add_argument("--pause", type=float, default=3)
ap.add_argument("--timeout", type=float, default=150)
ap.add_argument("--no-prewarm", action="store_true")
ap.add_argument("--warm", type=float, default=0)
ap.add_argument("--env", action="append", default=[])
ap.add_argument("--tones", default=os.path.join(os.path.dirname(__file__), "../../gpui/src/tones.rs"))
ap.add_argument("--log")
ap.add_argument("--expect-crash", action="store_true", help="pass only if the helper ends: for a build known to be broken")
a = ap.parse_args()

TEXTS = {
    "": "after how many long does the jio sim stop the incomming services?",
    "2": "i has went to the store yesterday and buyed some milk, can you tell me when does it opens tommorow",
}
tones = {i: {"id": i, "label": l, "instruction": t.replace('\\"', '"')} for i, l, t in
         re.findall(r'm\("(\w+)", "(\w+)", "((?:[^"\\]|\\.)*)"\)', open(a.tones, encoding="utf-8").read())}
tones["fix"] = {"id": "fix", "label": "Fix", "instruction": ""}

home = tempfile.mkdtemp(prefix="iris-gpu-")
for f in os.listdir(a.models):
    if f.endswith(".gguf"):
        os.link(os.path.join(a.models, f), os.path.join(home, f))
env = dict(os.environ, IRIS_LLAMA_MODELS=home, IRIS_LLAMA_DIR=os.path.dirname(os.path.abspath(a.brain)))
if a.gpu == "on":
    env |= {"IRIS_LLAMA_GPU": "vulkan", "IRIS_LLAMA_GPU_SOFTWARE": "1", "GGML_VK_VISIBLE_DEVICES": "0",
            "IRIS_LLAMA_PREFIX_SLOTS": "6", "IRIS_LLAMA_TIME_SCALE": "40"}
else:
    # `off` also rules out --picker force, as it would for a real card; no layers on one doesn't.
    env |= {"IRIS_LLAMA_GPU_LAYERS": "0"} if a.picker == "force" else {"IRIS_LLAMA_GPU": "off"}
env["IRIS_LLAMA_BACKEND_SAMPLING"] = a.picker
env |= dict(e.split("=", 1) for e in a.env)
log_path = a.log or os.path.join(home, "brain.log")
log = open(log_path, "w", encoding="utf-8")
p = subprocess.Popen([a.brain], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, encoding="utf-8", errors="replace", env=env)
said = queue.Queue()


def warmed(tone, limit):
    """Whether that tone's fixed text was read ahead: the helper saves it to a file soon after."""
    end = time.time() + limit
    while time.time() < end and p.poll() is None:
        if any(tone in f for _, _, files in os.walk(home) for f in files):
            return True
        time.sleep(0.2)
    return False


def last_prefix(answers):
    """How the latest answer got its fixed text. Its line lands in the log just after the answer."""
    for _ in range(20):
        found = re.findall(r"\(prefix \d+, ([\w ]+)\)", open(log_path, encoding="utf-8", errors="replace").read())
        if len(found) >= answers:
            return found[-1]
        time.sleep(0.2)
    return "unknown"


def read():
    for line in p.stdout:
        try:
            said.put(json.loads(line))
        except ValueError:
            pass
    said.put(None)


threading.Thread(target=read, daemon=True).start()


def send(o):
    try:
        p.stdin.write(json.dumps(o) + "\n")
        p.stdin.flush()
    except OSError:
        pass


def until(match, limit):
    """The first event `match` takes, None when the brain ended, "slow" when time ran out."""
    end = time.time() + limit
    while time.time() < end:
        try:
            e = said.get(timeout=max(0.01, end - time.time()))
        except queue.Empty:
            break
        if e is None:
            return None
        if match(e):
            return e
    return "slow"


def how_it_ended():
    rc = p.wait(timeout=20)
    return f"signal {signal.Signals(-rc).name}" if rc < 0 else f"exit code {rc} (0x{rc & 0xffffffff:08X})"


results, backend, ended = [], "", None
send({"op": "configure", "model": a.model, "idleMinutes": 30, "onboarded": True, "lightMode": True})
send({"op": "load", "model": a.model})
e = until(lambda e: e["event"] == "state" and e["state"] in ("ready", "failed"), a.timeout)
if not isinstance(e, dict) or e["state"] != "ready":
    results.append({"step": "load", "ok": False, "said": e})
    ended = how_it_ended() if e is None else None
else:
    e = until(lambda e: e["event"] == "hello", 20)
    backend = e.get("backend", "") if isinstance(e, dict) else ""
    print(f"loaded on {backend}", flush=True)
    if not a.no_prewarm:
        for t in ["professional", "friendly", "concise", "clearer", "funny", "fix"]:
            send({"op": "prewarm", "mode": tones[t], "glossary": [], "styleRules": []})
    for n, step in enumerate(a.steps.split(","), 1):
        name, which, again = re.fullmatch(r"([a-z]+)(\d*)(!?)", step).groups()
        warm = a.warm > 0 and n == 2
        if warm and not warmed(name, a.warm) and p.poll() is None:
            results.append({"step": step, "ok": False, "said": f"{name} wasn't warmed up in {a.warm:g} s", "s": 0})
            print(f"FAIL {n} {step}: {results[-1]['said']}", flush=True)
            break
        t0 = time.time()
        send({"op": "check", "id": n, "text": TEXTS[which], "mode": tones[name], "retry": bool(again), "background": False,
              "glossary": [], "styleRules": [], "looksForeign": False, "partialIntervalMs": 45})
        e = until(lambda e: e["event"] in ("finished", "failed") and e["id"] == n, a.timeout)
        took = round(time.time() - t0, 1)
        if e is None:
            ended = how_it_ended()
            results.append({"step": step, "ok": False, "said": "the brain ended: " + ended, "s": took})
        elif e == "slow":
            results.append({"step": step, "ok": False, "said": "no answer in time", "s": took})
        elif e["event"] == "failed":
            results.append({"step": step, "ok": False, "said": e["problem"]["note"], "s": took})
        else:
            results.append({"step": step, "ok": True, "said": e["result"]["text"], "s": took})
            if warm and (how := last_prefix(n)) not in ("slot", "restored", "trimmed"):
                results[-1] |= {"ok": False, "said": f"didn't use the warmed-up tone (prefix: {how})"}
        r = results[-1]
        print(f"{'ok  ' if r['ok'] else 'FAIL'} {n} {step:<13}{took:>6}s  {r['said']}", flush=True)
        if ended:
            break
        time.sleep(a.pause)
    # The saves and warm-ups Iris leaves for a quiet moment run now: they can end the brain too.
    if ended is None and p.poll() is not None:
        ended = how_it_ended()
if ended is None:
    p.stdin.close()
    try:
        p.wait(timeout=10)
    except subprocess.TimeoutExpired:
        p.kill()
log.close()
text = open(log_path, encoding="utf-8", errors="replace").read()
ok = bool(results) and all(r["ok"] for r in results) and ended is None
if not ok:
    print("---- the brain's log, last lines", *text.splitlines()[-40:], sep="\n")
else:
    print(*[l for l in text.splitlines() if l.startswith("llama: ")][-12:], sep="\n")
print(json.dumps({"ok": ok, "gpu": a.gpu, "backend": backend, "ended": ended,
                  "picker": a.picker,
                  "steps": [(r["step"], r["ok"]) for r in results],
                  # Not the "Try again" ones: those are meant to differ.
                  "answers": {r["step"]: r["said"] for r in results if r["ok"] and "!" not in r["step"]}}))
shutil.rmtree(home, ignore_errors=True)
sys.exit(0 if (ended is not None if a.expect_crash else ok) else 1)

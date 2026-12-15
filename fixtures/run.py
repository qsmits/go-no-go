"""Run a fixture end to end: build its geometry, store its requirements with the plugin, check.

    python3 fixtures/run.py stud_plate        prints the report, saves fixtures/out/stud_plate.sc

A fixture is fixtures/<name>.json: {"geometry": [steps] or "design": "file.sc",
"requirements": {"<body or design>": {"lines": [...], "process": "..."}}, "expect": {...}}.
"expect_since": {"0.56.0": {...}} replaces those keys of "expect" from that SolidCraft version on.
The plugin must be installed in .dev-plugins first (./dev-install.sh); expect checks the report.
"""
import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
CLI = os.environ.get("SOLIDCRAFT_CLI", "/Applications/SolidCraft.app/Contents/MacOS/solidcraft-cli")


def approval():
    return subprocess.run([os.path.join(ROOT, "dev-install.sh")], check=True, capture_output=True, text=True).stdout.strip()


def call(ap, entry, params):
    # The CLI's scripts reach plugin entries through plugin.run; the app and MCP also take
    # `go-no-go.<entry>` directly.
    path = os.path.join(ROOT, ".dev-plugins", "go-no-go")
    return {"command": "plugin.run", "params": {"path": path, "approval": ap, "entry": entry, "params": params}}


def run(name, ap):
    fx = json.load(open(os.path.join(HERE, name + ".json")))
    os.makedirs(os.path.join(HERE, "out"), exist_ok=True)
    steps = list(fx.get("geometry", []))
    for body, req in fx.get("requirements", {}).items():
        p = {"body": body, "lines": req["lines"]}
        if req.get("process"):
            p["process"] = req["process"]
        steps.append(call(ap, "set-requirements", p))
        if req.get("intent"):
            steps.append(call(ap, "set-intent", {"body": body, **req["intent"]}))
    steps.append({"command": "document.inspect", "params": {"timeline": False, "bodies": False}})
    steps.append(call(ap, "check", {}))
    steps.append({"command": "document.inspect", "params": {"timeline": False, "bodies": False}})
    script = os.path.join(HERE, "out", name + ".script.json")
    json.dump({"commands": steps}, open(script, "w"), indent=1)
    out = os.path.join(HERE, "out", name + ".out.json")
    args = [CLI, "--plugins-dir", os.path.join(ROOT, ".dev-plugins"), "--keep-plugin-approvals", "run", script,
            "--results", "--timings", "--quiet", "--json-out", out, "--save", os.path.join(HERE, "out", name + ".sc")]
    if fx.get("design"):
        args += ["--in", os.path.join(HERE, fx["design"])]
    p = subprocess.run(args, capture_output=True, text=True)
    if not os.path.exists(out):
        print(p.stdout[-2000:], p.stderr[-2000:])
        sys.exit(1)
    res = json.load(open(out))
    if isinstance(res, dict) and "error" in res:
        print("SCRIPT ERROR", json.dumps(res["error"])[:2000])
        sys.exit(1)
    timings = res.get("timings", []) if isinstance(res, dict) else []
    res = res["results"] if isinstance(res, dict) else res
    before, rep, after = res[-3], res[-2], res[-1]
    rep = rep.get("result", rep)
    rep = json.loads(rep) if isinstance(rep, str) else rep
    rep["_undo"] = [before.get("undo"), after.get("undo")]
    rep["_check_ms"] = round(timings[-2]["ms"]) if len(timings) >= 2 else None
    return fx, rep


def show(rep):
    print("STATUS  ", rep["status"])
    print("HEADLINE", rep["headline"])
    print("undo before/after check:", rep["_undo"], " check took", rep["_check_ms"], "ms")
    for t in rep["targets"]:
        for k in ("passed", "failed", "skipped", "unsupported", "unparsed"):
            for l in t[k]:
                print(f"  [{k:11}] {t['target']:8} {l['src']:40} {l['msg']}")
    for p in rep["problems"]:
        print("  PROBLEM  ", p["kind"], "|", p["text"])
    for a in rep["advisories"]:
        print("  ADVISORY ", "open " if a["open"] else "noted", a["kind"], "|", a["text"])
    for f in rep["intended_fits"]:
        print("  FIT      ", f["a"], f["b"], round(f["overlap_mm3"], 2), "|", f["why"])


def version(text):
    return tuple(int(n) for n in text.split()[-1].split("-")[0].split("."))


def expected(fx):
    """The fixture's expectations for the SolidCraft version under test."""
    here = version(subprocess.run([CLI, "--version"], check=True, capture_output=True, text=True).stdout)
    exp = dict(fx.get("expect", {}))
    for since in sorted(fx.get("expect_since", {}), key=version):
        if here >= version(since):
            exp.update(fx["expect_since"][since])
    return exp


def verify(fx, rep):
    """Compare the report with the fixture's expectations; returns failures."""
    exp = expected(fx)
    bad = []
    if "status" in exp and rep["status"] != exp["status"]:
        bad.append(f"status {rep['status']} != {exp['status']}")
    for k in ("passed", "failed", "unsupported", "skipped", "unparsed"):
        if k in exp.get("requirements", {}) and rep["requirements"][k] != exp["requirements"][k]:
            bad.append(f"{k} {rep['requirements'][k]} != {exp['requirements'][k]}")
    kinds = sorted(p["kind"] for p in rep["problems"])
    if "problem_kinds" in exp and kinds != sorted(exp["problem_kinds"]):
        bad.append(f"problem kinds {kinds} != {sorted(exp['problem_kinds'])}")
    if "fits" in exp and len(rep["intended_fits"]) != exp["fits"]:
        bad.append(f"fits {len(rep['intended_fits'])} != {exp['fits']}")
    for want in exp.get("failed_src", []):
        if not any(l["src"] == want for t in rep["targets"] for l in t["failed"]):
            bad.append(f"expected `{want}` to fail")
    for want in exp.get("advisory_kinds", []):
        if not any(a["kind"] == want for a in rep["advisories"]):
            bad.append(f"expected an advisory of kind {want}")
    kinds = sorted(a["kind"] for a in rep["advisories"])
    if "all_advisory_kinds" in exp and kinds != sorted(exp["all_advisory_kinds"]):
        bad.append(f"advisory kinds {kinds} != {sorted(exp['all_advisory_kinds'])}")
    if exp.get("no_undo_step") and rep["_undo"][0] != rep["_undo"][1]:
        bad.append(f"check added an undo step {rep['_undo']}")
    return bad


if __name__ == "__main__":
    ap = approval()
    names = sys.argv[1:] or sorted(f[:-5] for f in os.listdir(HERE) if f.endswith(".json"))
    failed = 0
    for n in names:
        print(f"=== {n}")
        fx, rep = run(n, ap)
        show(rep)
        bad = verify(fx, rep)
        print("RESULT  ", "ok" if not bad else "MISMATCH: " + "; ".join(bad))
        failed += bool(bad)
    sys.exit(1 if failed else 0)

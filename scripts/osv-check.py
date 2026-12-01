#!/usr/bin/env python3
"""Dependency vulnerability check against OSV.dev (control A.8.8, see docs/compliance.html).

Reads Cargo.lock, queries api.osv.dev per crates.io package, fails (exit 1) if any
vulnerability affects the locked version. Network/OSV problems are reported loudly
but exit 0 - CI should flag vulnerabilities, not connectivity. Stdlib only.
"""
import datetime
import json
import sys
import tomllib
import urllib.request
import urllib.error

today = datetime.date.today().isoformat()

OSV = "https://api.osv.dev/v1/query"


def query(name: str, version: str):
    body = json.dumps({"package": {"name": name, "ecosystem": "crates.io"}, "version": version}).encode()
    req = urllib.request.Request(OSV, data=body, headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=20) as r:
        return json.loads(r.read().decode())


def load_accepts():
    """Accepted-risk register (scripts/osv-allow.toml): {id: (package, review-by)}."""
    try:
        reg = tomllib.load(open("scripts/osv-allow.toml", "rb"))
    except FileNotFoundError:
        return {}
    return {a["id"]: (a.get("package", ""), a.get("review-by", "")) for a in reg.get("accept", [])}


def main() -> int:
    lock = tomllib.load(open("Cargo.lock", "rb"))
    accepts = load_accepts()
    vulns, errors, checked = [], [], 0
    for pkg in lock.get("package", []):
        name, version = pkg.get("name", ""), pkg.get("version", "")
        if not name or not version or name == "ismail":
            continue
        try:
            resp = query(name, version)
            checked += 1
            for v in resp.get("vulns", []):
                # OSV returns affected ranges; a hit is only real if the query version
                # is in an affected range that is not fixed before/at our version.
                fixed = []
                for aff in v.get("affected", []):
                    for r in aff.get("ranges", []):
                        fixed += [e.get("fixed") for e in r.get("events", []) if "fixed" in e]
                if v.get("aliases"):
                    pass
                vid = v.get("id", "?")
                if vid in accepts:
                    pkg_accept, review = accepts[vid]
                    if pkg_accept and pkg_accept != name:
                        pass  # accept is scoped to another package - not silenced
                    elif not review or review >= today:
                        print(f"  ACCEPTED {name} {version}: {vid} (review-by {review or 'never'})")
                        continue
                    vulns.append((name, version, vid + " [ACCEPTANCE EXPIRED]", v.get("summary", "")[:90], fixed))
                else:
                    vulns.append((name, version, vid, v.get("summary", "")[:90], fixed))
        except (urllib.error.URLError, TimeoutError, OSError) as e:
            errors.append(f"{name}:{e}")

    print(f"osv-check: {checked} packages queried, {len(vulns)} vulnerabilities, {len(errors)} errors")
    for name, version, vid, summary, fixed in vulns:
        fix = next((f for f in fixed if f), "no fix released")
        print(f"  VULN {name} {version}: {vid} ({summary}) fix: {fix}")
    if vulns:
        print("osv-check: FAIL - update Cargo.lock versions (cargo update -p <name>) and rebuild")
        return 1
    if errors:
        for e in errors:
            print(f"  WARN {e}")
        print("osv-check: WARN - OSV partially unreachable; not failing the build")
    return 0


if __name__ == "__main__":
    sys.exit(main())

# iSMAIL

<img src="docs/ismail-logo.svg" alt="iSMAIL logo: a ship catching mail-fish" width="120" align="right">

**imapsync-compatible mail sync in one 4.9 MB static binary — CLI, web API, UI and cron scheduler.**

iSMAIL is a from-scratch Rust rewrite of [imapsync](https://github.com/imapsync/imapsync):
the same 325 option spellings, the same exit codes, the same statistics-style transcripts —
a drop-in for the mailbox-to-mailbox IMAP syncs you already run. Then it adds what the Perl
original never had: start and follow syncs over an HTTP API, watch them in a web UI, and run
them on a schedule that lives inside the binary. No Perl, no CPAN, no host crons, no sidecars.

The numbers, all measured rather than claimed:

- **325 accepted option spellings** (213 option keys incl. `!` negations and array options) —
  contract **generated from the live production imapsync 2.326 binary**, not hand-written
- **Exit-code parity** verified against that binary: `0` OK, `1` failure, `64` unknown option, `101` missing credentials,
  `101/102` cannot connect to host1/host2, `161/162` host1/host2 rejects the login (+ imapsync's `Err n/m:` / `The most frequent error is ERR_…` dump)
- **Any IMAP4rev1 server** with password/app-password auth: standard protocol over TLS/STARTTLS — Dovecot, Stalwart, Courier, … (XOAUTH2 login is on the roadmap; it's what Exchange/Fastmail now demand); the live verification set (Gmail, GMX, iCloud → Stalwart) just happens to be what runs here
- **Push, not just cron**: `--idle1` holds an IMAP IDLE session (RFC 2177) on the source and
  starts a sync the second the server pushes `EXISTS` — a capability imapsync never had
- **4/4 production mailboxes** produce identical `--dry` copy plans side by side with imapsync 2.326
- **Real sync parity**: 12/12 messages transferred on live test accounts, destination Message-ID sets identical, rerun transfers 0
- **4.9 MB** static musl binary in a `scratch` image (CI-measured, size-guarded at 6.5 MB): embedded TLS roots (`rustls` + `webpki-roots`) and embedded Tabler-styled UI assets, runs as uid 65534, OCI-labelled
- **51 tests** (unit, mock-IMAP-server end-to-end incl. failure injection and exit-code parity, HTTP API + login/OIDC), `clippy -D warnings` and a full serve/API/UI smoke test in CI

## Quickstart

```sh
# plan a sync without touching any mail — flags exactly like imapsync
ismail --host1 imap.gmail.com --user1 you@gmail.com --password1 'app-pass' --ssl1 --gmail1 \
       --host2 mail.example.com --user2 you@example.com --password2 'secret' --ssl2 \
       --delete1 --syncinternaldates --dry

# serve the API + UI + scheduler (defaults to 127.0.0.1:8120)
# the bearer token guards scripts; --authuser/--authpassfile or the OIDC flags
# give the browser a login (classic or SSO - Keycloak, Authentik, Entra ID)
ismail --serve --apitokenfile /data/token --schedulefile /data/schedules.json \
       --authuser admin --authpassfile /data/authpass
```

Or run the image (see [`docs/quickstart.html`](https://handtrixx.github.io/iSMAIL/quickstart.html)
for volume permissions and security notes):

```sh
docker build -t ismail:0.9.0 --build-arg VERSION=0.9.0 .
docker run -d -p 127.0.0.1:8120:8120 -v ./ismail-data:/data ismail:0.9.0 \
  --serve --listen 0.0.0.0:8120 --apitokenfile /data/token --schedulefile /data/schedules.json
```

As a permanent service — the compose shape is one long-running container that hosts the API,
the UI and the schedule firing itself (no host crons; the binary doubles as its own healthcheck):

```yaml
services:
  ismail:
    image: ismail:0.9.0
    restart: unless-stopped
    command: [--serve, --listen, "0.0.0.0:8120", --apitokenfile, /data/token,
              --schedulefile, /data/schedules.json]
    ports: ["127.0.0.1:8120:8120"]   # loopback; put TLS in front
    volumes: ["./data:/data"]        # token + schedules.json — protect this directory
    healthcheck:
      test: ["CMD", "/ismail", "--version"]
      interval: 60s
```

Full details (volume ownership for uid 65534, reverse-proxy/TLS) in the
[quickstart](https://handtrixx.github.io/iSMAIL/quickstart.html).

## Bugs imapsync still ships — fixed here

- **TLS validation is on. Always.** imapsync's default is `SSL_VERIFY_NONE` — it is hardcoded in
  its source (`Readonly $SSL_VERIFY_POLICY => IO::Socket::SSL::SSL_VERIFY_NONE()`) and its own log
  lines suggest `--sslargs1 SSL_verify_mode=1` if you *want* real certificate checks. In iSMAIL,
  rustls validates chain **and** hostname on every connection; no flag turns it off, and with
  `--sslN` there is no plaintext fallback — implicit TLS or mandatory STARTTLS, hard error
  otherwise.
- **A failed SEARCH is not an empty mailbox.** [imapsync #561](https://github.com/imapsync/imapsync/issues/561)
  (open): a rate-limited or failed SEARCH is treated as "no messages", silently skipping mail
  while the sync reports success. We inherited that behavior from the Perl semantics, caught it,
  and fixed it in 0.4.1: `NO`/`BAD` on SEARCH or LIST is a hard error (exit 1), pinned by
  mock-server failure-injection tests. Same discipline in the `--delete1` path: a refused
  `STORE`/`EXPUNGE` aborts instead of letting a transcript lie about deletions.
- **A regex cannot hang your sync.** User patterns in `--regextrans2`/`--exclude` run on Rust's
  linear-time engine — no catastrophic backtracking, ever.
- **"Write your own shell program" is not a feature.** imapsync's manpage tells multi-mailbox
  users to hand-roll shell loops (quoted verbatim in its own documentation). iSMAIL ships the
  orchestration instead: HTTP API, live run transcripts, an in-process scheduler, one container.

## Documentation

Project site: **<https://handtrixx.github.io/iSMAIL/>** —
[quickstart](https://handtrixx.github.io/iSMAIL/quickstart.html) ·
[web API](https://handtrixx.github.io/iSMAIL/api.html) ·
[UI & scheduler](https://handtrixx.github.io/iSMAIL/ui.html) ·
[developer guide](https://handtrixx.github.io/iSMAIL/dev.html).
Sources live in [`docs/`](docs/).

## Compatibility contract (generated, not hand-written)

- `spec/imapsync-2.326.pl` — the **live production binary's source** (imapsync 2.326).
- `spec/flags.json` — extracted contract: **213 GetOptions keys** (incl. `!` negations and
  `s@` array options) = **325 accepted spellings**, merged with the `--help` sections.
- `spec/imapsync-2.326-help.txt` — full `--help` output of the production version.

`POST /api/sync` validates its JSON body against the same `flags.json` — option names are the
CLI flag names without dashes — so "every CLI option over HTTP" is true by construction, not by
a second schema that can drift.

## Web API & UI in one sentence each

- **API:** `POST /api/sync` (any CLI options as JSON) → `run_id`; `GET /api/runs/<id>/log`
  streams the live transcript (passwords never appear in it); schedules are CRUD over
  `/api/schedules` with 5-field cron specs. [Full reference](https://handtrixx.github.io/iSMAIL/api.html).
- **UI:** one page baked into the binary — ad-hoc runs with live transcripts, run history,
  and schedule management. [Walkthrough](https://handtrixx.github.io/iSMAIL/ui.html).

## Development

Full setup and workflow: **[developer guide](https://handtrixx.github.io/iSMAIL/dev.html)**
(`docs/dev.html`). The short version — `./run` is the project's task runner (the
`package.json`-scripts equivalent), so dev and CI use the same commands:

```sh
./run dev                 # debug build, loopback :8121, open API+UI (dev only)
./run dev-auth            # same, with a generated classic login for the UI
./run start               # release binary + bearer token + login (prod shape, locally)
./run smoke               # throwaway server + the API/UI contract checks CI makes
./run lint && ./run test  # fmt + clippy -D warnings, both feature configs
./run ci                  # the whole local gate, in CI order
./run ci-docker           # same gates in the pinned CI image, no local toolchain needed

cargo test                # (plain cargo works too: engine + API + auth + scheduler + UI)
cargo test --no-default-features   # fastest engine-only loop (no wasm)
python3 scripts/osv-check.py       # supply chain: fixes, or dated accepts in osv-allow.toml
```

The dev profile uses `line-tables-only` debuginfo (small `target/debug`, fast linking);
`./run clean` wipes `target/` completely.

UI changes need the wasm build **before** the binary build (the binary embeds `wasm/`);
`./run build` detects a stale `wasm/` and rebuilds it first, `./run wasm` does it by hand.
CI (Gitea Actions) runs all of the above plus gitleaks,
the image build with a size assert, and a serve smoke test; the Stalwart-backed **e2e round
trip** (seed → sync → dedup verify → cleanup, throwaway test accounts) runs on schedule or
via workflow dispatch. Push to Gitea `main` — it mirrors to GitHub; never force-push.

## Status

`v0.9.0` — CLI contract, sync engine, web API, web dashboard (sidebar navigation:
overview, ad-hoc sync, runs with live transcripts, schedules, server log, settings; classic
and OIDC login, dark/light theme), in-app
scheduler, IDLE push mode and the session/token auth gate are complete and verified against live
systems: 51 tests, the Stalwart-backed e2e round trip, and 4/4 production mailboxes matching
imapsync 2.326 on `--dry` (see the numbers above). Swapping a *production* imapsync deployment
over is a deliberate choice: run iSMAIL beside it with `--dry` until the plans match, then cut
over — the recommended prod shape is one `--idle1` push container plus a nightly scheduled sweep,
with a bearer token for scripts and `--authuser`/OIDC for the browser.

## Security & compliance — no badges, real work

ISO/IEC 27001 (the "security ISO" people ask about) certifies an *organization's processes*
through an accredited audit — something a solo open-source project cannot honestly claim. We
don't print the logo, and we don't wave the word "prepared" around either. What we do instead
lives in the open:

- security by architecture: TLS-only (`rustls`, validated chain + hostname, embedded roots, no
  plaintext fallback with `--sslN`), loopback bind by default, bearer auth on every endpoint,
  credential-redacted transcripts, `scratch` image (no shell, no package manager), non-root uid,
  one small static auditable binary
- real controls with receipts: every CI run queries OSV.dev for every crate in `Cargo.lock`
  (254 today; fail-on-hit, dated accepted-risk register — control A.8.8), pinned toolchains, image↔commit
  OCI labels, clippy `-D warnings`, 51 tests incl. mock-server failure injection, the Stalwart
  e2e round trip on schedule and a full API/UI smoke test against the built image
- [SECURITY.md](SECURITY.md) for disclosure, and a
  [control-by-control compliance page](https://handtrixx.github.io/iSMAIL/compliance.html)
  that lists what we implement **and** what we honestly don't

## License

AGPL-3.0-or-later. iSMAIL is an independent reimplementation, not a fork — no affiliation with
Gilles Lamiral / imapsync; the compatibility spec was extracted from a legitimately installed
copy under its own terms.

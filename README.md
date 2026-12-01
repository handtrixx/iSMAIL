# iSMAIL

<img src="docs/ismail-logo.svg" alt="iSMAIL logo: a ship catching mail-fish" width="120" align="right">

**imapsync-compatible mail sync in one 3.1 MB static binary — CLI, web API, UI and cron scheduler.**

iSMAIL is a from-scratch Rust rewrite of [imapsync](https://github.com/imapsync/imapsync):
the same 325 option spellings, the same exit codes, the same statistics-style transcripts —
a drop-in for the mailbox-to-mailbox IMAP syncs you already run. Then it adds what the Perl
original never had: start and follow syncs over an HTTP API, watch them in a web UI, and run
them on a schedule that lives inside the binary. No Perl, no CPAN, no host crons, no sidecars.

The numbers, all measured rather than claimed:

- **325 accepted option spellings** (213 option keys incl. `!` negations and array options) —
  contract **generated from the live production imapsync 2.326 binary**, not hand-written
- **Exit-code parity** verified against that binary: `0` OK, `1` failure, `64` unknown option, `101` missing credentials
- **Any IMAP4rev1 server** with password/app-password auth: standard protocol over TLS/STARTTLS — Dovecot, Stalwart, Courier, … (XOAUTH2 login is on the roadmap; it's what Exchange/Fastmail now demand); the live verification set (Gmail, GMX, iCloud → Stalwart) just happens to be what runs here
- **4/4 production mailboxes** produce identical `--dry` copy plans side by side with imapsync 2.326
- **Real sync parity**: 12/12 messages transferred on live test accounts, destination Message-ID sets identical, rerun transfers 0
- **3.13 MB** `scratch` image: static musl binary, embedded TLS roots (`rustls` + `webpki-roots`), runs as uid 65534, OCI-labelled
- **30 tests** (unit + mock-IMAP-server e2e), `clippy -D warnings` and a full serve/API/UI smoke test in CI

## Quickstart

```sh
# plan a sync without touching any mail — flags exactly like imapsync
ismail --host1 imap.gmail.com --user1 you@gmail.com --password1 'app-pass' --ssl1 --gmail1 \
       --host2 mail.example.com --user2 you@example.com --password2 'secret' --ssl2 \
       --delete1 --syncinternaldates --dry

# serve the API + UI + scheduler (defaults to 127.0.0.1:8120)
ismail --serve --apitokenfile /data/token --schedulefile /data/schedules.json
```

Or run the image (see [`docs/quickstart.html`](https://handtrixx.github.io/iSMAIL/quickstart.html)
for volume permissions and security notes):

```sh
docker build -t ismail:0.4.1 --build-arg VERSION=0.4.1 .
docker run -d -p 127.0.0.1:8120:8120 -v ./ismail-data:/data ismail:0.4.1 \
  --serve --listen 0.0.0.0:8120 --apitokenfile /data/token --schedulefile /data/schedules.json
```

As a permanent service — the compose shape is one long-running container that hosts the API,
the UI and the schedule firing itself (no host crons; the binary doubles as its own healthcheck):

```yaml
services:
  ismail:
    image: ismail:0.4.1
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

## Documentation

Project site: **<https://handtrixx.github.io/iSMAIL/>** —
[quickstart](https://handtrixx.github.io/iSMAIL/quickstart.html) ·
[web API](https://handtrixx.github.io/iSMAIL/api.html) ·
[UI & scheduler](https://handtrixx.github.io/iSMAIL/ui.html).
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

```sh
cargo test   # 30 tests: contract, production flag sets, mock-server e2e, API, scheduler
cargo clippy --all-targets -- -D warnings
```

CI (Gitea Actions) runs clippy, tests, the image build (with a < 4 MB size assert) and a serve
smoke test (auth, UI, transcript hygiene, schedule CRUD).

## Status

`v0.4.1` — CLI contract, sync engine, web API, UI and scheduler are complete and verified
against live systems (see the numbers above). Swapping a *production* imapsync deployment over
is a deliberate choice: run iSMAIL beside it with `--dry` until the plans match, then cut over.

## Security — no badges, on purpose

ISO/IEC 27001 (the "security ISO" people ask about) certifies an *organization's processes*
through an accredited audit — something a solo open-source project cannot honestly claim.
We don't print the logo. What we do is security by architecture, and that's checkable right
here: TLS-only (`rustls`, validated certificate chains, embedded roots, no plaintext fallback),
loopback bind by default, bearer auth on every endpoint, transcripts that redact credentials,
a `scratch` image with no shell and no package manager, non-root uid, one small static binary
you can audit.

## License

AGPL-3.0-or-later. iSMAIL is an independent reimplementation, not a fork — no affiliation with
Gilles Lamiral / imapsync; the compatibility spec was extracted from a legitimately installed
copy under its own terms.

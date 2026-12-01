# iSMAIL

Rust rewrite of [imapsync](https://github.com/imapsync/imapsync) with **100%
command-line compatibility** — same option spellings, same exit codes, drop-in.

Tracker: `homelab/tracker` #100 (revival of this repo, formerly a TS CRUD demo
kept under `old-ts/` for reference).

## Compatibility contract (generated, not hand-written)

- `spec/imapsync-2.326.pl` — the **live production binary's source** (imapsync
  2.326 from the `imapsync` container on handtrixxx.com).
- `spec/flags.json` — extracted contract: **213 GetOptions keys** (incl. `!`
  negations and `s@` array options) = **325 accepted spellings**, merged with
  the `--help` sections for documentation.
- `spec/imapsync-2.326-help.txt` — full `--help` output of the production version.

Exit codes verified live against the production binary:

| situation | exit code |
|---|---|
| `--help` / `--version` | 0 |
| unknown option | **64** |
| missing credentials | **101** |
| sync OK | **0** |
| sync/protocol/auth failure | **1** |

## Phases (tracker #100)

1. ✅ CLI contract + parser (`src/options.rs`) + test harness
2. ✅ evaluation: vandelay replaces the *migration* role but is not
   imapsync-compatible; jmap-client (Apache-2.0) usable for the Stalwart side
3. ✅ engine core: `src/imap.rs` (sync IMAP client, rustls + webpki-roots —
   pure Rust, static-friendly) + `src/sync.rs` (folder automap / f1f2 /
   regextrans2, include/exclude, Message-ID dedup, APPEND with
   INTERNALDATE+flags, APPENDUID, `--delete1`, gmail/office presets)
   - verified: mock-server e2e (copies, APPENDUID, dry never appends) and
     live TLS handshake vs mail.handtrixxx.com:993 (LOGIN rejection of dummy
     creds proves the full protocol path)
4. ⏳ hardening: XOAUTH2 token plumbing (Gmail needs an OAuth client;
   production uses app passwords today), COPYAPPEND same-server path,
   post-copy flag resync, regex `--exclude` (v1 is substring), log format
5. ⏳ parity runs on the **host** (sandbox cannot reach gmail:993),
   side-by-side `--dry` with Perl imapsync until plans match, then swap
6. ⏳ re-scope tracker #63

## Checks

```sh
cargo test    # 17 tests: contract, production lines, mock-server e2e
```

## Website

Static project site lives in [`docs/`](docs/index.html) (GitHub Pages-ready: serve the repo `docs/` folder).

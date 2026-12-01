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
| (iSMAIL) valid line, engine not implemented yet | 1 |

## Phases (tracker #100)

1. ✅ CLI contract + parser (this crate, `src/options.rs`) + test harness
2. ✅ evaluation: vandelay replaces the *migration* role but is not
   imapsync-compatible; jmap-client (Apache-2.0) usable for the Stalwart side
3. ⏳ IMAP engine (UID sync, COPYAPPEND/APPENDUID, SSL/STARTTLS), XOAUTH2 for
   Gmail/iCloud, `--gmail1` etc. presets
4. ⏳ parity runs against the four production mailboxes, side-by-side with Perl
   imapsync until results are identical, then swap
5. ⏳ re-scope tracker #63

## Checks

```sh
cargo test    # contract + production command lines parse identically
```

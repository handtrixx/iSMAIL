#!/usr/bin/env python3
"""e2e seed/verify/cleanup for the CI pipeline (scripts in .gitea/workflows/ci.yml).

Round-trip against Stalwart throwaway test accounts ONLY (ismail-src@ /
ismail-dst@handtrixxx.com - see kb stalwart-management-api). imaplib is stdlib;
runs inside python:3.12-alpine from the runner.

usage: e2e_seed.py seed|verify|cleanup
env:   HOST U1 P1 U2 P2 TAG   (TAG is unique per CI run; never printed)

seed:    APPEND 3 unique + 1 Message-ID duplicate into the SRC INBOX.
verify:  DST INBOX must contain exactly the 3 unique Message-IDs (the
         duplicate must have been deduped by iSMAIL). exit 1 on mismatch.
cleanup: delete + expunge every message with a TAG Message-ID on both sides.

Passwords are read from the environment and NEVER printed.
"""
import imaplib
import os
import sys

IDS = [f"<{t}>" for t in (
    "e2e-1", "e2e-2", "e2e-3",  # unique
)]


def msg(tag, n, marker=None):
    mid = IDS[n]
    marker = marker or str(n)
    return (
        f"Subject: ismail e2e {tag}\r\n"
        f"From: seed@handtrixxx.com\r\n"
        f"Message-ID: {mid}\r\n"
        f"Date: Tue, 02 Dec 2026 12:00:00 +0100\r\n"
        f"\r\nismail CI e2e body {tag} {marker}\r\n"
    ).encode()


def conn(user, pw):
    m = imaplib.IMAP4_SSL(os.environ["HOST"], 993)
    m.login(user, pw)
    return m


def main():
    mode = sys.argv[1]
    tag = os.environ["TAG"]
    host, u1, p1, u2, p2 = (os.environ[k] for k in ("HOST", "U1", "P1", "U2", "P2"))

    if mode == "seed":
        m = conn(u1, p1)
        m.select("INBOX")
        # unique Message-IDs are stamped with the run tag so parallel/repeat
        # runs never collide: rewrite the ID lines with the tag inside.
        for n in range(3):
            body = msg(tag, n).replace(
                f"Message-ID: {IDS[n]}".encode(),
                f"Message-ID: <{tag}-{IDS[n][1:-1]}>".encode(),
            )
            m.append("INBOX", None, imaplib.Time2Internaldate(0), body)
        # duplicate: same Message-ID as message 1, different body marker
        dup = msg(tag, 0, "dup")
        dup = dup.replace(
            f"Message-ID: {IDS[0]}".encode(),
            f"Message-ID: <{tag}-{IDS[0][1:-1]}>".encode(),
        )
        m.append("INBOX", None, imaplib.Time2Internaldate(0), dup)
        m.logout()
        print("seeded 4 messages (3 unique + 1 duplicate Message-ID)")
    elif mode == "verify":
        m = conn(u2, p2)
        m.select("INBOX")
        # Stalwart rejects single-quoted search strings (2026-12-03: BAD
        # "Invalid sequence set") - IMAP quoted strings use double quotes.
        typ, data = m.search(None, "TEXT", f'"ismail e2e {tag}"')
        found = len(data[0].split()) if typ == "OK" else 0
        m.logout()
        # dedup semantics (verified against imapsync): the Message-ID
        # duplicate must NOT have been copied -> exactly 3 tagged messages.
        if found != 3:
            print(f"FAIL: dst has {found} tagged messages, expected 3 (dedup)")
            sys.exit(1)
        print("verify OK: 3 copied, duplicate deduped")
    elif mode == "cleanup":
        for user, pw in ((u1, p1), (u2, p2)):
            m = conn(user, pw)
            m.select("INBOX")
            typ, data = m.search(None, "TEXT", f'"ismail e2e {tag}"')
            if typ == "OK" and data[0].strip():
                # Stalwart wants one comma-separated sequence set; the space
                # list imaplib returns parses as separate args (2026-12-03:
                # BAD Unsupported message data item name).
                m.store(b",".join(data[0].split()), "+FLAGS", "\\Deleted")
                m.expunge()
            m.logout()
        print("cleaned both sides")
    else:
        print("mode must be seed|verify|cleanup")
        sys.exit(2)


if __name__ == "__main__":
    main()

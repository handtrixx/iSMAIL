# Security Policy

## Supported versions

| version | supported |
|---|---|
| latest (currently 0.4.x) | ✅ |
| everything else | ❌ (single-maintainer 0.x project — always run the latest) |

## Reporting a vulnerability

Use **GitHub private vulnerability reporting** on this repo:
<https://github.com/handtrixx/iSMAIL/security/advisories/new>.
You may expect an acknowledgement within about a week (this is a hobby project — but a serious
one), a fix released before any disclosure, and credit if you want it.

In scope: credential leakage into logs/transcripts, TLS/hostname-validation bypass, API
authentication bypass, memory safety / code execution via hostile server or input, sync
correctness that silently loses or duplicates mail.

Out of scope: behavior that is documented operator opt-in (e.g. plaintext login when you omit
`--sslN`), attacks requiring local access to the host or to the API bearer token, and flooding
a self-hosted instance.

## Security posture (summary)

TLS-only transport with `rustls` — chain **and** hostname validation always on, no opt-out;
`--sslN` means implicit TLS or mandatory STARTTLS with a hard error, never a silent plaintext
fallback. Bearer auth, loopback bind by default. Credential redaction in every transcript and
debug trace. `scratch` image (no shell, no dependencies), non-root, one static auditable
binary. Dependencies checked against OSV.dev in CI with a dated accepted-risk register.

The full control-by-control list, including what we do **not** do, is on the public
compliance page: <https://handtrixx.github.io/iSMAIL/compliance.html>.
We are not ISO/IEC 27001 certified and claim no badge — that page is what preparation looks
like for a project this size.

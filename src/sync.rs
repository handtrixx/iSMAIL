//! Sync engine: folder resolution, presets, dry planning, copy loop.
//! Engine role mirrors imapsync's core (source -> dest, one way, no duplicates).

use crate::imap::Imap;
use crate::options::Parsed;

pub struct Config {
    pub h1: String,
    pub p1: u16,
    pub u1: String,
    pub pw1: String,
    pub tls1: bool,
    pub h2: String,
    pub p2: u16,
    pub u2: String,
    pub pw2: String,
    pub tls2: bool,
    pub tok1: Option<String>,
    pub tok2: Option<String>,
    pub dry: bool,
    pub delete1: bool,
    pub sync_duplicates: bool,
    pub folders_only: Vec<String>,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub f1f2: Vec<String>,
    pub regextrans2: Vec<String>,
}

fn port_or(values: &std::collections::HashMap<String, String>, key: &str, dflt: u16) -> u16 {
    values.get(key).and_then(|v| v.parse().ok()).unwrap_or(dflt)
}

/// Expand provider preset macros (subset: gmail1/2, office1/2) the way
/// imapsync's Options/specific presets do - host, port, implicit TLS.
pub fn apply_presets(p: &Parsed, cfg: &mut Config) {
    if p.flags.get("gmail1").copied().unwrap_or(false) {
        cfg.h1 = "imap.gmail.com".into();
        cfg.p1 = 993;
        cfg.tls1 = true;
    }
    if p.flags.get("gmail2").copied().unwrap_or(false) {
        cfg.h2 = "imap.gmail.com".into();
        cfg.p2 = 993;
        cfg.tls2 = true;
    }
    if p.flags.get("office1").copied().unwrap_or(false) {
        cfg.h1 = "outlook.office365.com".into();
        cfg.p1 = 993;
        cfg.tls1 = true;
    }
    if p.flags.get("office2").copied().unwrap_or(false) {
        cfg.h2 = "outlook.office365.com".into();
        cfg.p2 = 993;
        cfg.tls2 = true;
    }
}

pub fn config_from(p: &Parsed) -> Config {
    let v = &p.values;
    // imapsync 2.326 line 1799: portN defaults to 993 when sslN is set, 143
    // otherwise. Negations land under the base key ("--nossl1" => ssl1=false).
    let ssl1 = p.flags.get("ssl1").copied().unwrap_or(false);
    let ssl2 = p.flags.get("ssl2").copied().unwrap_or(false);
    let mut cfg = Config {
        h1: v.get("host1").cloned().unwrap_or_default(),
        p1: port_or(v, "port1", if ssl1 { 993 } else { 143 }),
        u1: v.get("user1").cloned().unwrap_or_default(),
        pw1: v.get("password1").cloned().unwrap_or_default(),
        tls1: p.flags.get("ssl1").copied().unwrap_or(true),
        h2: v.get("host2").cloned().unwrap_or_default(),
        p2: port_or(v, "port2", if ssl2 { 993 } else { 143 }),
        u2: v.get("user2").cloned().unwrap_or_default(),
        pw2: v.get("password2").cloned().unwrap_or_default(),
        tls2: p.flags.get("ssl2").copied().unwrap_or(true),
        dry: p.flags.get("dry").copied().unwrap_or(false),
        delete1: p.flags.get("delete1").copied().unwrap_or(false),
        sync_duplicates: p.flags.get("syncduplicates").copied().unwrap_or(false),
        tok1: v.get("oauthaccesstoken1").cloned(),
        tok2: v.get("oauthaccesstoken2").cloned(),
        folders_only: p.lists.get("folder").cloned().unwrap_or_default(),
        include: p.lists.get("include").cloned().unwrap_or_default(),
        exclude: p.lists.get("exclude").cloned().unwrap_or_default(),
        f1f2: p.lists.get("f1f2").cloned().unwrap_or_default(),
        regextrans2: p.lists.get("regextrans2").cloned().unwrap_or_default(),
    };
    apply_presets(p, &mut cfg);
    cfg
}

/// imapsync --automap: a source folder with a special-use flag maps to the
/// destination folder carrying the same flag (first one in LIST order,
/// matching imapsync's "already assigned" behaviour).
pub fn automap_special(
    src_flags: &[String],
    dst_folders: &[(Vec<String>, String)],
) -> Option<String> {
    for flag in ["\\sent", "\\trash", "\\drafts", "\\junk"] {
        if !src_flags.iter().any(|f| f.eq_ignore_ascii_case(flag)) {
            continue;
        }
        if let Some((_, name)) = dst_folders
            .iter()
            .find(|(fl, _)| fl.iter().any(|f| f.eq_ignore_ascii_case(flag)))
        {
            return Some(name.clone());
        }
    }
    None
}

/// Map a source folder to its destination name: explicit --f1f2 pairs
/// ("src:dst"), then --regextrans2 s/x/y/ substitutions, else identity (automap).
pub fn map_folder(f1: &str, cfg: &Config) -> String {
    for pair in &cfg.f1f2 {
        if let Some((a, b)) = pair.split_once(':') {
            if a == f1 {
                return b.to_string();
            }
        }
    }
    let mut f2 = f1.to_string();
    for re in &cfg.regextrans2 {
        // imapsync style s<delim>pattern<delim>replacement<delim>[flags]
        if let Some(body) = re.strip_prefix('s') {
            if let Some(delim) = body.chars().next() {
                if let Some(inner) = body
                    .get(delim.len_utf8()..)
                    .and_then(|b| b.strip_suffix(delim))
                {
                    if let Some((pat, rep)) = inner.split_once(delim) {
                        f2 = f2.replace(pat, rep);
                    }
                }
            }
        }
    }
    f2
}

/// imapsync --include/--exclude take Perl regexes (m/x/ or bare); match against
/// the whole folder name. Falls back to substring when the regex fails to compile.
pub fn re_match(pat: &str, folder: &str) -> bool {
    let bare = {
        let p = pat.trim();
        let m_form = p
            .strip_prefix('m')
            .filter(|r| matches!(r.chars().next(), Some(c) if !c.is_alphanumeric()));
        if let Some(rest) = m_form.or_else(|| p.strip_prefix('/')) {
            let d = rest.chars().next().unwrap_or('/');
            let body = &rest[d.len_utf8()..];
            if d == '{' {
                body.strip_suffix('}').unwrap_or(body)
            } else {
                body.split(d).next().unwrap_or("")
            }
        } else {
            p
        }
    };
    match regex::Regex::new(bare) {
        Ok(re) => re.is_match(folder),
        Err(_) => folder.contains(bare),
    }
}

pub fn selected_folders(mut list: Vec<String>, cfg: &Config) -> Vec<String> {
    if !cfg.folders_only.is_empty() {
        list.retain(|f| cfg.folders_only.iter().any(|x| x == f));
    }
    if !cfg.include.is_empty() {
        list.retain(|f| cfg.include.iter().any(|x| re_match(x, f)));
    }
    list.retain(|f| !cfg.exclude.iter().any(|x| re_match(x, f)));
    list
}

/// imapsync 2.326 failure classes for the connect/login phase, with the exit
/// codes and transcript wording verified live against the production container
/// on handtrixxx.com 2026-12-04 (`imapsync ... --dry --nolog`):
///   host1 LOGIN NO       -> exit 161 EXIT_AUTHENTICATION_FAILURE_USER1
///   host2 LOGIN NO       -> exit 162 EXIT_AUTHENTICATION_FAILURE_USER2
///   host1 refused/offline -> ERR_CONNECTION_FAILURE_HOST1 (101, source line 861)
/// imapsync picks the exit code of the most frequent error type; iSMAIL stops at
/// the first failure, so that failure's class decides.
pub struct SyncError {
    /// process exit code (imapsync EXIT_*)
    pub code: i32,
    /// name used in "Exiting with return value N (NAME)"
    pub name: &'static str,
    /// ERR_* class used in the "most frequent error" advice line
    pub err_type: &'static str,
    /// one-line message for stderr / the API transcript
    pub msg: String,
    /// imapsync "Err 1/1: Host1 failure: ..." line
    pub err_line: String,
    /// set for authentication failures: imapsync names the account to check
    pub check_user: Option<String>,
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.msg)
    }
}

impl std::fmt::Debug for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "SyncError({} {} {}: {})",
            self.code, self.name, self.err_type, self.msg
        )
    }
}

/// Any other engine failure keeps imapsync's generic permanent-failure code.
impl From<std::io::Error> for SyncError {
    fn from(e: std::io::Error) -> Self {
        let msg = e.to_string();
        SyncError {
            code: 1,
            name: "EX_PERM: permanent problem",
            err_type: "ERR_UNCLASSIFIED",
            err_line: msg.clone(),
            msg,
            check_user: None,
        }
    }
}

fn is_auth_rejection(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::PermissionDenied
}

/// Classify a failed connect/login into the imapsync exit-code family.
fn classify(
    side: u8,
    host: &str,
    port: u16,
    user: &str,
    token: Option<&str>,
    e: std::io::Error,
) -> SyncError {
    let msg = format!("{host}: {e}");
    if is_auth_rejection(&e) {
        let mech = if token.is_some() { "XOAUTH2" } else { "LOGIN" };
        SyncError {
            code: if side == 1 { 161 } else { 162 },
            name: if side == 1 {
                "EXIT_AUTHENTICATION_FAILURE_USER1"
            } else {
                "EXIT_AUTHENTICATION_FAILURE_USER2"
            },
            err_type: if side == 1 {
                "ERR_AUTHENTICATION_FAILURE_USER1"
            } else {
                "ERR_AUTHENTICATION_FAILURE_USER2"
            },
            err_line: format!(
                "Host{side} failure: Error login on [{host}] with user [{user}] auth [{mech}]: {e}"
            ),
            check_user: Some(user.to_string()),
            msg,
        }
    } else {
        SyncError {
            code: if side == 1 { 101 } else { 102 },
            name: if side == 1 {
                "EXIT_CONNECTION_FAILURE_HOST1"
            } else {
                "EXIT_CONNECTION_FAILURE_HOST2"
            },
            err_type: if side == 1 {
                "ERR_CONNECTION_FAILURE_HOST1"
            } else {
                "ERR_CONNECTION_FAILURE_HOST2"
            },
            err_line: format!(
                "Host{side} failure: can not open imap connection on host{side} \
                 [{host}] port [{port}] with user [{user}]: {e}"
            ),
            check_user: None,
            msg,
        }
    }
}

/// Connection retries for transient failures only: connection/TLS/IO errors are
/// retried 3 times with growing backoff (an iSMAIL extension for the in-app
/// scheduler - upstream imapsync 2.326 gives up on the first failed connect).
/// An authentication rejection is NEVER retried here: imapsync logs in once and
/// exits EXIT_AUTHENTICATION_FAILURE_USERn, and hammering repeated failed LOGINs
/// makes GMX/1&1 anti-bot state worse (observed live on pooh85@gmx.de).
fn connect(
    side: u8,
    host: &str,
    port: u16,
    user: &str,
    pw: &str,
    token: Option<&str>,
    tls: bool,
) -> Result<Imap, SyncError> {
    let mut last_err = None;
    for attempt in 0..3u64 {
        match try_connect(host, port, user, pw, token, tls) {
            Ok(c) => return Ok(c),
            Err(e) => {
                let permanent = is_auth_rejection(&e);
                last_err = Some(e);
                if permanent {
                    break;
                }
                if attempt < 2 {
                    #[cfg(not(test))]
                    let delay = std::time::Duration::from_secs(2 * (attempt + 1));
                    #[cfg(test)]
                    let delay = std::time::Duration::from_millis(10);
                    std::thread::sleep(delay);
                }
            }
        }
    }
    Err(classify(side, host, port, user, token, last_err.unwrap()))
}

fn try_connect(
    host: &str,
    port: u16,
    user: &str,
    pw: &str,
    token: Option<&str>,
    tls: bool,
) -> std::io::Result<Imap> {
    match establish(host, port, user, pw, token, tls, false) {
        Ok(c) => Ok(c),
        Err(e) => {
            // One ID-lead retry (still at most one LOGIN per attempt, and
            // connect() does not repeat this): RFC 2971 ID with name
            // "imapsync" - we are an imapsync-compatible client. GMX answers a
            // bogus "authentication failed" to rustls sessions that carry no ID
            // or an unknown ID name (seen live on pooh85@gmx.de 2026-12-04,
            // while the OpenSSL-based imapsync logs in fine), and GMX's
            // 2026-12-01-era gate needed any ID at all: "NO Unsafe Login".
            // Upstream imapsync 2.326 never sends ID, so the no-ID first attempt
            // keeps full parity; servers that do not know ID reply BAD and it is
            // ignored.
            if is_auth_rejection(&e) {
                establish(host, port, user, pw, token, tls, true)
            } else {
                Err(e)
            }
        }
    }
}

fn establish(
    host: &str,
    port: u16,
    user: &str,
    pw: &str,
    token: Option<&str>,
    tls: bool,
    with_id: bool,
) -> std::io::Result<Imap> {
    let (mut c, _greeting) = Imap::connect(host, port, tls)?;
    c.capability()?;
    if tls && port != 993 {
        if c.starttls_offered() {
            c.starttls(host)?;
        } else {
            return Err(std::io::Error::other(format!(
                "{host}: no STARTTLS capability and port is not 993"
            )));
        }
    }
    if with_id {
        c.send_id();
    }
    match token {
        Some(tok) => c.authenticate_xoauth2(user, tok)?,
        None => c.login(user, pw)?,
    }
    Ok(c)
}

/// Plan (dry) or execute the sync, emitting an imapsync-2.326-style transcript
/// (spec/log-format-imapsync.md). Returns the run statistics.
pub fn run(
    cfg: &Config,
    out: &mut impl std::fmt::Write,
) -> Result<crate::report::Stats, SyncError> {
    let t0 = std::time::Instant::now();
    let start_wall = crate::report::now_wall();
    crate::report::preamble(out, cfg, crate::options::contract().len());
    let mut src = connect(
        1,
        &cfg.h1,
        cfg.p1,
        &cfg.u1,
        &cfg.pw1,
        cfg.tok1.as_deref(),
        cfg.tls1,
    )?;
    let mut dst = connect(
        2,
        &cfg.h2,
        cfg.p2,
        &cfg.u2,
        &cfg.pw2,
        cfg.tok2.as_deref(),
        cfg.tls2,
    )?;
    let src_folders = src.list()?;
    let dst_folders = dst.list()?;
    crate::report::folders_listing(out, "Host1: folders list:", &src_folders);
    crate::report::folders_listing(out, "Host2: folders list:", &dst_folders);
    let src_folder_flags = src_folders.clone();
    let dst_folders_list = dst_folders.clone();
    let f1s = selected_folders(src_folders.into_iter().map(|(_, n)| n).collect(), cfg);
    let known2: std::collections::HashSet<String> =
        dst_folders.iter().map(|(_, n)| n.clone()).collect();
    let mut s = crate::report::Stats {
        folders_total: f1s.len(),
        folders_synced: 0,
        transferred: 0,
        skipped: 0,
        dup1: 0,
        dup2: 0,
        void1: 0,
        void2: 0,
        not_in_h1: 0,
        deleted1: 0,
        deleted2: 0,
        bytes_xfer: 0,
        bytes_skip: 0,
        biggest: 0,
        secs: 0.0,
        start_wall,
        end_wall: String::new(),
    };
    let n = f1s.len();
    let src_flags: std::collections::HashMap<String, Vec<String>> = src_folder_flags
        .into_iter()
        .map(|(fl, n)| (n, fl))
        .collect();
    for (i, f1) in f1s.iter().enumerate() {
        let f2 = {
            let m = map_folder(f1, cfg);
            if m == *f1 {
                // identity mapping: let special-use automap override (imapsync does)
                automap_special(
                    src_flags.get(f1).map(Vec::as_slice).unwrap_or(&[]),
                    &dst_folders_list,
                )
                .unwrap_or(m)
            } else {
                m
            }
        };
        crate::report::folder_header(out, i + 1, n, f1, &f2);
        let n1 = src.select(f1)?;
        let uids = src.uid_search_all()?;
        // destination index (also in dry: the plan must match what a real run
        // would do - this is what we diff against Perl imapsync --dry output)
        let mut dest_msgids: std::collections::HashSet<String> = Default::default();
        let mut n2 = 0u64;
        let mut d_void = 0usize;
        let mut d_dup = 0usize;
        if known2.contains(&f2) {
            n2 = dst.select(&f2)?;
            let (set, voids, dups) = header_index(&mut dst)?;
            dest_msgids = set;
            s.void2 += voids;
            s.dup2 += dups;
            d_void = voids;
            d_dup = dups;
        } else {
            let _ = writeln!(
                out,
                "Host2: folder [{f2}] doesn't exist, will be created{}",
                if cfg.dry {
                    " (not really since --dry mode)"
                } else {
                    ""
                }
            );
            if !cfg.dry {
                dst.create(&f2)?;
                n2 = dst.select(&f2)?;
            }
        }
        crate::report::folder_counts(out, f1, n1, &f2, n2);
        let mut matched = 0usize;
        let mut f_dup1 = 0usize;
        let mut seen_src: std::collections::HashSet<String> = Default::default();
        for uid in uids {
            let meta = src.uid_fetch_meta(uid)?;
            let mid = meta
                .header
                .as_deref()
                .and_then(message_id)
                .unwrap_or_default();
            if mid.is_empty() {
                // imapsync (source line ~2792): "no wanted headers so we ignore
                // this message" - counted void + skipped, bytes counted skipped
                s.void1 += 1;
                s.skipped += 1;
                s.bytes_skip += meta.size;
                let _ = writeln!(out, "Host1: {f1}/{uid} size {} ignored (no wanted headers so we ignore this message. To solve this: use --addheader)", meta.size);
                continue;
            }
            if !seen_src.insert(mid.clone()) {
                // imapsync: within-host1 duplicate counted, and NOT copied
                // unless --syncduplicates (source line ~2806).
                s.dup1 += 1;
                f_dup1 += 1;
                if !cfg.sync_duplicates {
                    s.skipped += 1;
                    continue;
                }
            }
            if dest_msgids.contains(&mid) {
                matched += 1;
                s.skipped += 1;
                s.dup2 += 1;
                let _ = writeln!(
                    out,
                    "Host2: msguid [{mid}] found in both folders: [{f1}] and [{f2}], not copied"
                );
                continue;
            }
            s.transferred += 1;
            let _ = writeln!(out, "Copy #{} from {f1} (UID {uid}) to {f2}", s.transferred);
            if cfg.dry {
                dest_msgids.insert(mid.clone());
                continue;
            }
            let body = src.uid_fetch_body(uid)?;
            s.bytes_xfer += body.len() as u64;
            s.biggest = s.biggest.max(body.len() as u64);
            dst.append(&f2, &body, &meta.flags, &meta.internaldate)?;
            dest_msgids.insert(mid.clone());
            if cfg.delete1 {
                src.uid_store(uid, "+FLAGS", &["\\Deleted".to_string()])?;
                src.expunge()?;
                s.deleted1 += 1;
            }
        }
        let _ = writeln!(
            out,
            "Host1: folder [{f1}] selected {n1} messages, duplicates {f_dup1}"
        );
        let _ = writeln!(
            out,
            "Host2: folder [{f2}] selected {n2} messages, duplicates {d_dup}"
        );
        // imapsync counts identified (headered, deduped) host2 messages missing on host1
        s.not_in_h1 += (n2 as usize).saturating_sub(d_void + d_dup + matched);
        s.folders_synced += 1;
    }
    src.logout()?;
    dst.logout()?;
    s.secs = t0.elapsed().as_secs_f64();
    s.end_wall = crate::report::now_wall();
    crate::report::stats(out, &s, cfg);
    Ok(s)
}

/// Message-ID set of every message in the currently selected destination folder.
/// Message-ID set + counts of headerless and duplicate-message-id messages
/// (imapsync's "void (noheader)" and "duplicates" per folder).
fn header_index(
    c: &mut Imap,
) -> std::io::Result<(std::collections::HashSet<String>, usize, usize)> {
    let mut set = std::collections::HashSet::new();
    let mut voids = 0usize;
    let mut dups = 0usize;
    for uid in c.uid_search_all()? {
        let m = c.uid_fetch_meta(uid)?;
        match m.header.as_deref().and_then(message_id) {
            Some(id) => {
                if !set.insert(id) {
                    dups += 1;
                }
            }
            None => voids += 1,
        }
    }
    Ok((set, voids, dups))
}

fn message_id(header: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(header).to_lowercase();
    let (_, rest) = s.split_once("message-id:")?;
    let id = rest.trim_start().lines().next()?.trim();
    Some(id.to_string())
}

/// One IDLE watch connection to the source INBOX (used by --idle1 and the
/// serve push supervisor).
pub fn watch(
    cfg: &Config,
    idle_wait: std::time::Duration,
) -> Result<crate::imap::IdleEvent, SyncError> {
    let mut c = connect(
        1,
        &cfg.h1,
        cfg.p1,
        &cfg.u1,
        &cfg.pw1,
        cfg.tok1.as_deref(),
        cfg.tls1,
    )?;
    c.select("INBOX")?;
    Ok(c.idle(idle_wait)?)
}

/// iSMAIL extension (--idle1): RFC 2177 push mode instead of time-based schedules.
/// Sync a round, then watch the source INBOX; a server push retriggers immediately.
/// Only the wait survives failures: a failed round retries after `backoff` (never
/// waits - if the destination is down the push for the next mail would hang the
/// watcher), and a dropped watch reconnects. `rounds` is a test bound; None = forever.
pub fn idle_loop(
    cfg: &Config,
    out: &mut impl std::fmt::Write,
    rounds: Option<usize>,
    idle_wait: std::time::Duration,
    backoff: std::time::Duration,
) -> std::io::Result<u64> {
    let mut done = 0usize;
    loop {
        let round_ok = match run(cfg, out) {
            Ok(_stats) => true,
            Err(e) => {
                let _ = writeln!(
                    out,
                    "Idle: sync round failed: {e} - retrying in {}s",
                    backoff.as_secs()
                );
                false
            }
        };
        done += 1;
        if let Some(m) = rounds {
            if done >= m {
                return Ok(done as u64);
            }
        }
        if !round_ok {
            std::thread::sleep(backoff);
            continue;
        }
        let _ = writeln!(
            out,
            "Idle: round {done} complete, watching INBOX of {} (RFC 2177 IDLE)",
            cfg.h1
        );
        // persistent watch: renew without consuming a round, reconnect on drops
        loop {
            match watch(cfg, idle_wait) {
                Ok(crate::imap::IdleEvent::Exists) => {
                    let _ = writeln!(
                        out,
                        "Idle: push (EXISTS) on INBOX of {} - syncing now",
                        cfg.h1
                    );
                    break;
                }
                Ok(crate::imap::IdleEvent::Renew) => continue, // re-issue IDLE (< 29 min server cap)
                Ok(crate::imap::IdleEvent::Dropped) => {
                    let _ = writeln!(
                        out,
                        "Idle: server closed the IDLE session - reconnecting in {}s",
                        backoff.as_secs()
                    );
                    std::thread::sleep(backoff);
                }
                Err(e) => {
                    let _ = writeln!(
                        out,
                        "Idle: watch connection failed: {e} - retrying in {}s",
                        backoff.as_secs()
                    );
                    std::thread::sleep(backoff);
                }
            }
        }
    }
}

#[cfg(test)]
mod mock_tests;

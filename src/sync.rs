//! Sync engine: folder resolution, presets, dry planning, copy loop.
//! Engine role mirrors imapsync's core (source -> dest, one way, no duplicates).

use crate::imap::Imap;
use crate::options::Parsed;

pub struct Config {
    pub h1: String, pub p1: u16, pub u1: String, pub pw1: String, pub tls1: bool,
    pub h2: String, pub p2: u16, pub u2: String, pub pw2: String, pub tls2: bool,
    pub tok1: Option<String>, pub tok2: Option<String>,
    pub dry: bool,
    pub delete1: bool,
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
        cfg.h1 = "imap.gmail.com".into(); cfg.p1 = 993; cfg.tls1 = true;
    }
    if p.flags.get("gmail2").copied().unwrap_or(false) {
        cfg.h2 = "imap.gmail.com".into(); cfg.p2 = 993; cfg.tls2 = true;
    }
    if p.flags.get("office1").copied().unwrap_or(false) {
        cfg.h1 = "outlook.office365.com".into(); cfg.p1 = 993; cfg.tls1 = true;
    }
    if p.flags.get("office2").copied().unwrap_or(false) {
        cfg.h2 = "outlook.office365.com".into(); cfg.p2 = 993; cfg.tls2 = true;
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
                if let Some(inner) = body.get(delim.len_utf8()..).and_then(|b| b.strip_suffix(delim)) {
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

fn connect(host: &str, port: u16, user: &str, pw: &str, token: Option<&str>, tls: bool) -> std::io::Result<Imap> {
    let (mut c, _greeting) = Imap::connect(host, port, tls)?;
    c.capability()?;
    if tls && port != 993 {
        if c.starttls_offered() {
            c.starttls(host)?;
        } else {
            return Err(std::io::Error::other(format!("{host}: no STARTTLS capability and port is not 993")));
        }
    }
    c.send_id(); // GMX insists on RFC 2971 ID before LOGIN ("Unsafe Login" otherwise)
    match token {
        Some(tok) => c.authenticate_xoauth2(user, tok)?,
        None => c.login(user, pw)?,
    }
    Ok(c)
}

/// Plan (dry) or execute the sync. Returns number of messages copied.
pub fn run(cfg: &Config, out: &mut impl std::fmt::Write) -> std::io::Result<usize> {
    let mut src = connect(&cfg.h1, cfg.p1, &cfg.u1, &cfg.pw1, cfg.tok1.as_deref(), cfg.tls1)?;
    let mut dst = connect(&cfg.h2, cfg.p2, &cfg.u2, &cfg.pw2, cfg.tok2.as_deref(), cfg.tls2)?;
    let f1s = selected_folders(src.list_all()?, cfg);
    let known2: std::collections::HashSet<String> = dst.list_all()?.into_iter().collect();
    let mut copied = 0usize;
    for f1 in &f1s {
        let f2 = map_folder(f1, cfg);
        src.select(f1)?;
        let uids = src.uid_search_all()?;
        if !known2.contains(&f2) {
            let _ = writeln!(out, "Folder {f2} would be created");
        }
        // destination index (also in dry: the plan must match what a real run
        // would do - this is what we diff against Perl imapsync --dry output)
        let dest_msgids = if known2.contains(&f2) {
            dst.select(&f2)?;
            header_index(&mut dst)?
        } else {
            if !cfg.dry {
                dst.create(&f2)?;
                dst.select(&f2)?;
            }
            Default::default()
        };
        for uid in uids {
            let meta = src.uid_fetch_meta(uid)?;
            let mid = meta.header.as_deref()
                .and_then(|h| message_id(h))
                .unwrap_or_default();
            if !mid.is_empty() && dest_msgids.contains(&mid) {
                continue; // already synced, no duplicates
            }
            copied += 1;
            let _ = writeln!(out, "Copy #{copied} from {f1} (UID {uid}) to {f2}");
            if cfg.dry {
                continue;
            }
            let body = src.uid_fetch_body(uid)?;
            dst.append(&f2, &body, &meta.flags, &meta.internaldate)?;
            if cfg.delete1 {
                src.uid_store(uid, "+FLAGS", &["\\Deleted".to_string()])?;
                src.expunge()?;
            }
        }
    }
    src.logout()?;
    dst.logout()?;
    Ok(copied)
}

/// Message-ID set of every message in the currently selected destination folder.
fn header_index(c: &mut Imap) -> std::io::Result<std::collections::HashSet<String>> {
    let mut set = std::collections::HashSet::new();
    for uid in c.uid_search_all()? {
        let m = c.uid_fetch_meta(uid)?;
        if let Some(h) = m.header.as_deref() {
            if let Some(id) = message_id(h) {
                set.insert(id);
            }
        }
    }
    Ok(set)
}

fn message_id(header: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(header).to_lowercase();
    let (_, rest) = s.split_once("message-id:")?;
    let id = rest.trim_start().lines().next()?.trim();
    Some(id.to_string())
}

#[cfg(test)]
mod mock_tests;

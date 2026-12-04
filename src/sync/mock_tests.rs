//! End-to-end tests against a scripted mini IMAP server: the client and the
//! sync loop must speak real protocol. Two connections to the same mock:
//! the first plays the source (2 messages, Message-ID m1@x), the second the
//! destination (2 different messages, d1@x) so the copy path runs.

use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

const MSG: &str = "From: a@x\r\nSubject: t\r\n\r\nhello\r\n";

fn handle_conn(
    sock: TcpStream,
    appended: Arc<AtomicUsize>,
    fail: Option<&str>,
    idle_push: Option<&str>,
    need_id: Option<&AtomicBool>,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(sock.try_clone()?);
    let mut w = sock;
    let mut is_dst = false; // set when the client logs in as the "dst-u" account
    let mut idle_tag = String::new();
    w.write_all(b"* OK IMAP4rev1 mock\r\n")?;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let Some(tag) = line.split_whitespace().next().map(str::to_string) else {
            continue;
        };
        let up = line.to_uppercase();
        // failure injection: answer NO to the named command (server error simulation)
        if let Some(f) = fail {
            if up.contains(f) {
                w.write_all(format!("{tag} NO simulated server failure\r\n").as_bytes())?;
                continue;
            }
        }
        if up.trim() == "DONE" {
            w.write_all(format!("{} OK IDLE terminated\r\n", idle_tag).as_bytes())?;
        } else if up.contains("LOGIN") {
            // GMX-style gates (seen live): LOGIN NO until an RFC 2971 ID has
            // been seen - 2026-12-01 said "NO Unsafe Login", 2026-12-04 said
            // "NO authentication failed" (bogus) for rustls sessions without
            // a known ID name. The client must retry once leading with ID.
            if let Some(g) = need_id {
                if !g.load(Ordering::SeqCst) {
                    w.write_all(format!("{tag} NO authentication failed\r\n").as_bytes())?;
                    continue;
                }
            }
            is_dst = up.contains("DST");
            w.write_all(format!("{tag} OK LOGIN ok\r\n").as_bytes())?;
        } else if up.contains(" ID ") {
            if let Some(g) = need_id {
                g.store(true, Ordering::SeqCst);
            }
            w.write_all(format!("{tag} OK ID done\r\n").as_bytes())?;
        } else if up.contains("IDLE") {
            idle_tag = tag.clone();
            w.write_all(b"+ idling\r\n")?;
            if let Some(p) = idle_push {
                w.write_all(p.as_bytes())?;
            }
        } else if up.contains("CAPABILITY") {
            w.write_all(b"* CAPABILITY IMAP4rev1 STARTTLS LITERAL+ IDLE\r\n")?;
            w.write_all(format!("{tag} OK\r\n").as_bytes())?;
        } else if up.contains("LIST") {
            w.write_all(b"* LIST (\\HasNoChildren) \".\" \"INBOX\"\r\n")?;
            w.write_all(format!("{tag} OK\r\n").as_bytes())?;
        } else if up.contains("SELECT") {
            w.write_all(b"* 2 EXISTS\r\n")?;
            w.write_all(format!("{tag} OK SELECT\r\n").as_bytes())?;
        } else if up.contains("UID SEARCH") {
            w.write_all(b"* SEARCH 11 12\r\n")?;
            w.write_all(format!("{tag} OK\r\n").as_bytes())?;
        } else if up.contains("FETCH") && up.contains("HEADER.FIELDS") {
            // answer per requested UID so source messages have distinct ids
            let uid = line.split_whitespace().nth(3).unwrap_or("11");
            let hdr = format!(
                "Message-ID: <{}{uid}@x>\r\n\r\n",
                if is_dst { 'd' } else { 'm' }
            );
            w.write_all(format!(
                "* 1 FETCH (UID {uid} FLAGS (\\Seen) INTERNALDATE \"01-Dec-2026 10:00:00 +0100\" RFC822.SIZE {} BODY[HEADER.FIELDS (MESSAGE-ID)] {{{}}}\r\n",
                MSG.len(), hdr.len()
            ).as_bytes())?;
            w.write_all(hdr.as_bytes())?;
            w.write_all(format!("{tag} OK\r\n").as_bytes())?;
        } else if up.contains("FETCH") {
            w.write_all(format!("* 1 FETCH {{{}}}\r\n", MSG.len()).as_bytes())?;
            w.write_all(MSG.as_bytes())?;
            w.write_all(format!("{tag} OK\r\n").as_bytes())?;
        } else if up.contains("APPEND") {
            // literal announced at end of command line: "{N}"
            let n: usize = line
                .trim()
                .rsplit('{')
                .next()
                .unwrap()
                .trim_end_matches('}')
                .parse()
                .unwrap();
            // real servers (Stalwart verified 2026-12-01) demand the continuation
            // before they consume the literal
            w.write_all(b"+ Ready for 1 bytes\r\n")?;
            w.flush()?;
            let mut buf = vec![0u8; n + 2];
            reader.read_exact(&mut buf)?;
            appended.fetch_add(1, Ordering::SeqCst);
            w.write_all(format!("{tag} OK [APPENDUID 1 99] Appended\r\n").as_bytes())?;
        } else if up.contains("STORE") || up.contains("EXPUNGE") || up.contains("CREATE") {
            w.write_all(format!("{tag} OK\r\n").as_bytes())?;
        } else if up.contains("LOGOUT") {
            w.write_all(b"* BYE\r\n")?;
            w.write_all(format!("{tag} OK\r\n").as_bytes())?;
            return Ok(());
        } else {
            w.write_all(format!("{tag} OK\r\n").as_bytes())?;
        }
    }
}

fn spawn_mock() -> (u16, Arc<AtomicUsize>) {
    spawn_mock_with(None)
}

/// `fail`: command substring that the SOURCE connection answers with NO.
fn spawn_mock_with(fail: Option<&'static str>) -> (u16, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let appended = Arc::new(AtomicUsize::new(0));
    let a = appended.clone();
    std::thread::spawn(move || {
        for i in 0..2u8 {
            if let Ok((s, _)) = l.accept() {
                let a2 = a.clone();
                let f = if i == 0 { fail } else { None };
                std::thread::spawn(move || {
                    let _ = handle_conn(s, a2, f, None, None);
                });
            }
        }
    });
    (port, appended)
}

/// IDLE-mode mock: the Nth accepted connection pushes `pushes[N]` after +idling
/// (only the watcher connection ever sends IDLE, so index = watcher sequence).
fn spawn_mock_idle(pushes: &'static [&'static str]) -> (u16, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let appended = Arc::new(AtomicUsize::new(0));
    let a = appended.clone();
    std::thread::spawn(move || {
        for i in 0..8u8 {
            if let Ok((s, _)) = l.accept() {
                let a2 = a.clone();
                let p = pushes.get(i as usize).copied();
                std::thread::spawn(move || {
                    let _ = handle_conn(s, a2, None, p, None);
                });
            }
        }
    });
    (port, appended)
}

fn cfg(port: u16) -> Config {
    Config {
        h1: "127.0.0.1".into(),
        p1: port,
        u1: "u".into(),
        pw1: "p".into(),
        tls1: false,
        h2: "127.0.0.1".into(),
        p2: port,
        u2: "dst-u".into(),
        pw2: "p".into(),
        tls2: false,
        tok1: None,
        tok2: None,
        dry: false,
        delete1: false,
        sync_duplicates: false,
        folders_only: vec![],
        include: vec![],
        exclude: vec![],
        f1f2: vec![],
        regextrans2: vec![],
    }
}

/// GMX gate replay (both observed NO texts trigger the same retry path):
/// the client must NOT send ID by default (upstream imapsync 2.326 never
/// does - verified against the live container) but retry once leading with
/// ID, then complete the sync.
#[test]
fn gmx_auth_gate_retry_leads_with_id_then_syncs() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let appended = Arc::new(AtomicUsize::new(0));
    let got_id = Arc::new(AtomicBool::new(false));
    let a = appended.clone();
    let g = got_id.clone();
    std::thread::spawn(move || {
        for i in 0..3u8 {
            if let Ok((s, _)) = l.accept() {
                let a2 = a.clone();
                // the first two connections play the source (rejected, then
                // accepted once ID arrived); the third is the destination
                let gate = if i < 2 { Some(g.clone()) } else { None };
                std::thread::spawn(move || {
                    let _ = handle_conn(s, a2, None, None, gate.as_deref());
                });
            }
        }
    });
    let mut out = String::new();
    let s = run(&cfg(port), &mut out).expect("sync survives the Unsafe Login gate");
    assert!(
        got_id.load(Ordering::SeqCst),
        "client retried with ID: {out}"
    );
    assert_eq!(s.transferred, 2, "two copies: {out}");
    assert_eq!(appended.load(Ordering::SeqCst), 2);
}

#[test]
fn e2e_copies_two_messages_with_appenduid() {
    let (port, appended) = spawn_mock();
    let mut out = String::new();
    let s = run(&cfg(port), &mut out).expect("sync runs");
    assert_eq!(s.transferred, 2, "two copies: {out}");
    assert_eq!(appended.load(Ordering::SeqCst), 2);
    assert!(
        out.contains("Copy #1 from INBOX (UID 11) to INBOX"),
        "{out}"
    );
    assert!(
        out.contains("Copy #2 from INBOX (UID 12) to INBOX"),
        "{out}"
    );
    // transcript sections present (log parity target 1)
    assert!(out.contains("++++ Statistics"), "{out}");
    assert!(out.contains("Messages transferred"), "{out}");
    assert!(out.contains("Detected 0 errors"), "{out}");
}

#[test]
fn dry_plan_output() {
    let (port, _appended) = spawn_mock();
    let mut c = cfg(port);
    c.dry = true;
    c.delete1 = true;
    let mut out = String::new();
    let s = run(&c, &mut out).expect("dry runs");
    assert_eq!(s.transferred, 2, "dry counts the plan: {out}");
    assert!(
        out.contains("Copy #1 from INBOX (UID 11) to INBOX"),
        "{out}"
    );
    assert!(
        out.contains("Copy #2 from INBOX (UID 12) to INBOX"),
        "{out}"
    );
    assert_eq!(_appended.load(Ordering::SeqCst), 0, "dry never appends");
}

#[test]
fn regex_include_exclude() {
    assert!(re_match(r"m{^INBOX$}", "INBOX"));
    assert!(!re_match(r"m{^INBOX$}", "INBOX/Sub"));
    assert!(re_match("Werbung", "Werbung/2024"));
    assert!(!re_match("m{[invalid(}", "x")); // falls back to substring
    assert!(re_match("mbox", "the mbox folder")); // bare regex, NOT m/x/ form
}

#[test]
fn regex_include_filters_folders() {
    let mut c = cfg(0);
    c.include = vec!["m{^INBOX}".to_string()];
    c.exclude = vec!["m{Gel[oeä]scht}".to_string()];
    let kept = selected_folders(
        vec![
            "INBOX".into(),
            "INBOX/Sub".into(),
            "Gesendet".into(),
            "Gelöscht".into(),
        ],
        &c,
    );
    assert_eq!(kept, vec!["INBOX", "INBOX/Sub"]);
}

#[test]
fn folder_mapping() {
    let mut c = cfg(0);
    c.f1f2 = vec!["INBOX:INBOX2".to_string()];
    assert_eq!(map_folder("INBOX", &c), "INBOX2");
    c.f1f2.clear();
    c.regextrans2 = vec!["s/Archiv/Archive/".to_string()];
    assert_eq!(map_folder("Archiv/2024", &c), "Archive/2024");
}

#[test]
fn ssl_flag_sets_default_port_like_perl() {
    // imapsync 2.326 line 1799: portN ||= sslN ? 993 : 143
    let sv = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let p = crate::options::parse(&sv(&[
        "--host1",
        "a",
        "--user1",
        "u",
        "--password1",
        "x",
        "--ssl1",
        "--host2",
        "b",
        "--user2",
        "v",
        "--password2",
        "y",
        "--nossl2",
    ]))
    .unwrap();
    let c = config_from(&p);
    assert_eq!(c.p1, 993);
    assert!(c.tls1);
    assert_eq!(c.p2, 143);
    assert!(!c.tls2);
    // explicit port always wins
    let p2 = crate::options::parse(&sv(&[
        "--host1",
        "a",
        "--user1",
        "u",
        "--password1",
        "x",
        "--ssl1",
        "--port1",
        "143",
        "--host2",
        "b",
        "--user2",
        "v",
        "--password2",
        "y",
    ]))
    .unwrap();
    assert_eq!(config_from(&p2).p1, 143);
}

#[test]
fn special_use_automap() {
    let dst = vec![
        (vec!["\\Trash".to_string()], "Deleted Items".to_string()),
        (vec!["\\Sent".to_string()], "Sent Items".to_string()),
        (vec!["\\HasNoChildren".to_string()], "Archive".to_string()),
    ];
    assert_eq!(
        automap_special(&["\\HasNoChildren".into(), "\\Sent".into()], &dst).as_deref(),
        Some("Sent Items")
    );
    assert_eq!(
        automap_special(&["\\HasNoChildren".into()], &dst).as_deref(),
        None // no special flag -> identity mapping stays
    );
}

#[test]
fn gmail_preset_expands() {
    let p = crate::options::parse(&[
        "--gmail1".to_string(),
        "--host2".to_string(),
        "x".to_string(),
    ])
    .unwrap();
    let c = config_from(&p);
    assert_eq!(c.h1, "imap.gmail.com");
    assert_eq!(c.p1, 993);
    assert!(c.tls1);
}

#[test]
fn message_id_extraction() {
    let h = b"Message-ID: <ABC@Example>\r\nDate: x\r\n";
    assert_eq!(message_id(h).as_deref(), Some("<abc@example>"));
}

#[test]
fn search_no_is_a_hard_error_not_an_empty_mailbox() {
    // imapsync bug #561 class: server NO on SEARCH must never look like "nothing to sync".
    let (port, appended) = spawn_mock_with(Some("UID SEARCH"));
    let mut out = String::new();
    let r = run(&cfg(port), &mut out);
    assert!(
        r.is_err(),
        "NO on UID SEARCH must abort the sync, got Ok: {out}"
    );
    assert_eq!(
        appended.load(Ordering::SeqCst),
        0,
        "nothing may be copied past a failed SEARCH"
    );
    assert!(format!("{:?}", r.unwrap_err()).contains("UID SEARCH failed"));
}

#[test]
fn list_no_is_a_hard_error() {
    let (port, _a) = spawn_mock_with(Some("LIST"));
    let mut out = String::new();
    assert!(
        run(&cfg(port), &mut out).is_err(),
        "NO on LIST must not look like an empty account"
    );
}

/// Exit-code parity, verified live against the production 2.326 container on
/// handtrixxx.com 2026-12-04: a rejected host1 LOGIN exits 161
/// (EXIT_AUTHENTICATION_FAILURE_USER1) and prints imapsync's error dump.
/// The retry policy is part of the contract: at most one plain LOGIN plus one
/// ID-lead LOGIN. The old loop retried every failure 3x, i.e. 6 failed LOGINs
/// per round - which is exactly what makes GMX anti-bot state worse.
#[test]
fn host1_login_rejection_exits_161_without_a_retry_storm() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let logins = Arc::new(AtomicUsize::new(0));
    let cnt = logins.clone();
    std::thread::spawn(move || {
        for _ in 0..4u8 {
            if let Ok((s, _)) = l.accept() {
                let c = cnt.clone();
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(s.try_clone().unwrap());
                    let mut w = s;
                    w.write_all(b"* OK IMAP4rev1 mock\r\n").unwrap();
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 {
                            return;
                        }
                        let tag = line.split_whitespace().next().unwrap_or("a").to_string();
                        let up = line.to_uppercase();
                        if up.contains("LOGIN") {
                            c.fetch_add(1, Ordering::SeqCst);
                            let _ = w.write_all(
                                format!("{tag} NO authentication failed\r\n").as_bytes(),
                            );
                        } else if up.contains("CAPABILITY") {
                            w.write_all(b"* CAPABILITY IMAP4rev1 ID\r\n").unwrap();
                            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
                        } else {
                            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
                        }
                    }
                });
            }
        }
    });
    let mut out = String::new();
    let e = run(&cfg(port), &mut out).unwrap_err();
    assert_eq!(e.code, 161, "imapsync EXIT_AUTHENTICATION_FAILURE_USER1");
    assert_eq!(e.name, "EXIT_AUTHENTICATION_FAILURE_USER1");
    assert_eq!(e.err_type, "ERR_AUTHENTICATION_FAILURE_USER1");
    assert!(
        e.err_line
            .starts_with("Host1 failure: Error login on [127.0.0.1]"),
        "{e:?}"
    );
    assert_eq!(e.check_user.as_deref(), Some("u"));
    assert_eq!(
        logins.load(Ordering::SeqCst),
        2,
        "one LOGIN without ID, one with ID, then give up"
    );
}

#[test]
fn host2_login_rejection_exits_162() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let appended = Arc::new(AtomicUsize::new(0));
    let a = appended.clone();
    std::thread::spawn(move || {
        for i in 0..3u8 {
            if let Ok((s, _)) = l.accept() {
                let a2 = a.clone();
                std::thread::spawn(move || {
                    // connection 0 plays the source, the rest reject LOGIN
                    let f = if i == 0 { None } else { Some("LOGIN") };
                    let _ = handle_conn(s, a2, f, None, None);
                });
            }
        }
    });
    let mut out = String::new();
    let e = run(&cfg(port), &mut out).unwrap_err();
    assert_eq!(
        e.code, 162,
        "imapsync EXIT_AUTHENTICATION_FAILURE_USER2: {e}"
    );
    assert_eq!(e.err_type, "ERR_AUTHENTICATION_FAILURE_USER2");
    assert!(
        e.err_line.contains("Host2 failure: Error login on"),
        "{e:?}"
    );
    assert_eq!(
        appended.load(Ordering::SeqCst),
        0,
        "a rejected destination must copy nothing"
    );
}

#[test]
fn refused_host1_exits_101_connection_failure_host1() {
    // port 1 is reserved: nothing listens, the connect is refused (same shape
    // the CI smoke drives). imapsync 2.326 class line 861: 101.
    let mut c = cfg(1);
    c.p1 = 1;
    let mut out = String::new();
    let e = run(&c, &mut out).unwrap_err();
    assert_eq!(e.code, 101, "imapsync EXIT_CONNECTION_FAILURE_HOST1");
    assert_eq!(e.name, "EXIT_CONNECTION_FAILURE_HOST1");
    assert_eq!(e.err_type, "ERR_CONNECTION_FAILURE_HOST1");
    assert!(
        e.err_line.contains("can not open imap connection on host1"),
        "{e:?}"
    );
    assert!(e.check_user.is_none(), "not a credentials problem");
}

#[test]
fn delete1_store_refusal_is_a_hard_error() {
    // the transcript must never claim a source deletion that the server refused
    let (port, _a) = spawn_mock_with(Some("UID STORE"));
    let mut c = cfg(port);
    c.delete1 = true;
    let mut out = String::new();
    let r = run(&c, &mut out);
    assert!(
        r.is_err(),
        "refused UID STORE in the delete1 path must abort"
    );
    assert!(format!("{:?}", r.unwrap_err()).contains("UID STORE"));
}

#[test]
fn idle_push_triggers_the_next_round() {
    // accept order: idx0/1 = round 1 (src,dst), idx2 = watcher -> EXISTS push
    let (port, appended) = spawn_mock_idle(&["", "", "* 3 EXISTS\r\n"]);
    let mut out = String::new();
    let n = idle_loop(
        &cfg(port),
        &mut out,
        Some(2),
        std::time::Duration::from_secs(5),
        std::time::Duration::from_millis(50),
    )
    .expect("idle loop returns at its round bound");
    assert_eq!(n, 2);
    assert_eq!(
        appended.load(Ordering::SeqCst),
        4,
        "each round copies 2 messages"
    );
    assert!(out.contains("watching INBOX"), "{out}");
    assert!(out.contains("push (EXISTS)"), "{out}");
}

#[test]
fn idle_session_drop_reconnects_and_push_still_drives() {
    // watcher 1 gets BYE (drop -> backoff -> reconnect), watcher 2 gets the EXISTS
    let (port, appended) = spawn_mock_idle(&["", "", "* BYE server closing\r\n", "* 3 EXISTS\r\n"]);
    let mut out = String::new();
    let n = idle_loop(
        &cfg(port),
        &mut out,
        Some(2),
        std::time::Duration::from_secs(5),
        std::time::Duration::from_millis(50),
    )
    .expect("idle loop survives a dropped IDLE session");
    assert_eq!(n, 2);
    assert_eq!(appended.load(Ordering::SeqCst), 4);
    assert!(out.contains("closed the IDLE session"), "{out}");
}

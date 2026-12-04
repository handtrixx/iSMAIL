//! Phase 7: web API. Hand-rolled HTTP/1.1 (std only) - the fat-image goal is
//! one static binary, no async runtime. The API surface IS the CLI contract:
//! POST /api/sync takes the same options as command line flags.
//!
//! Endpoints:
//!   GET  /api/version          -> {"version":..., "contract": N}
//!   POST /api/sync             -> {"run_id":N}   body = {"host1":"...", "dry":true, ...}
//!   GET  /api/runs             -> run summaries
//!   GET  /api/runs/<id>/log    -> full transcript (text/plain, grows while running)
//!   GET  /api/logs             -> server event log (ring buffer, newest last)
//!   GET  /api/config           -> read-only server info (version, listen, auth
//!                                  modes, uptime) - secrets are never included
//! Auth: optional bearer token (--apitoken / --apitokenfile). Bind to 127.0.0.1
//! by default; expose via reverse proxy with TLS. Static UI assets (GET /,
//! /app.js, /app.wasm) stay public - a browser cannot attach a bearer header
//! to script loads - everything under /api/ stays behind the token check.

use crate::{options, sched, sync, VERSION};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct RunMeta {
    pub id: u64,
    pub dry: bool,
    pub state: String, // queued | running | done
    pub exit: Option<i32>,
    pub started: u64,
    pub source: String, // api | sched:<id>
}

struct Run {
    meta: RunMeta,
    log: String,
}

#[derive(Clone)]
struct State {
    runs: Arc<Mutex<BTreeMap<u64, Run>>>,
    next_id: Arc<Mutex<u64>>,
    sync_lock: Arc<Mutex<()>>, // one sync at a time (same safety as the CLI loop)
    token: Option<String>,
    schedules: Arc<Mutex<BTreeMap<u64, sched::Schedule>>>,
    next_sched: Arc<Mutex<u64>>,
    sched_file: String,
    // v0.7 UI login: classic creds and/or OIDC produce `ismail_session`
    // cookies; the bearer token path is untouched (scripts stay scriptable).
    auth: crate::auth::Cfg,
    sessions: crate::auth::Sessions,
    oidc_rt: crate::auth::OidcState,
    // v0.9 dashboard: server event log for the UI Logs page (ring buffer),
    // plus listen/started for the read-only Settings page (/api/config).
    event_log: Arc<Mutex<VecDeque<String>>>,
    listen: String,
    started: u64,
}

/// Append one stamped line to the in-memory server event log (Logs page).
/// Ring buffer of the last 300 events; messages must never contain secrets.
fn log_event(st: &State, msg: &str) {
    let stamp = sched::now_local()
        .format(sched::STAMP_FMT)
        .unwrap_or_default();
    let mut q = st.event_log.lock().unwrap();
    q.push_back(format!("{stamp} {msg}"));
    while q.len() > 300 {
        q.pop_front();
    }
}

/// persist the schedule table after every change (crash-safe via rename)
fn persist(st: &State) {
    let list: Vec<sched::Schedule> = st.schedules.lock().unwrap().values().cloned().collect();
    let _ = sched::save(&st.sched_file, &list);
}

/// Convert a JSON option object into CLI tokens, validated against the same
/// flags.json contract the CLI uses. This is what makes "all CLI commands via
/// the API" true by construction.
pub fn spec_to_tokens(v: &serde_json::Value) -> Result<Vec<String>, String> {
    let contract = options::contract();
    let obj = v.as_object().ok_or("body must be a JSON object")?;
    let mut toks = Vec::new();
    for (name, val) in obj {
        let spec = contract
            .get(name)
            .ok_or_else(|| format!("unknown option: --{name}"))?;
        let values: Vec<&serde_json::Value> = if spec.multi {
            match val {
                serde_json::Value::Array(a) => a.iter().collect(),
                other => vec![other],
            }
        } else {
            vec![val]
        };
        for one in values {
            if spec.ftype == "flag" {
                match one.as_bool() {
                    Some(true) => toks.push(format!("--{name}")),
                    Some(false) => {
                        let neg = format!("no{name}");
                        if contract.contains_key(&neg) {
                            toks.push(format!("--{neg}"));
                        } else {
                            return Err(format!("option --{name} cannot be set false"));
                        }
                    }
                    _ => return Err(format!("--{name} needs a boolean")),
                }
            } else {
                let s = match one {
                    serde_json::Value::String(s) => s.clone(),
                    other @ (serde_json::Value::Number(_) | serde_json::Value::Bool(_)) => {
                        other.to_string()
                    }
                    _ => return Err(format!("--{name} needs a scalar value")),
                };
                toks.push(format!("--{name}"));
                toks.push(s);
            }
        }
    }
    Ok(toks)
}

/// Validate an option spec against the CLI contract and launch a run.
/// Shared by POST /api/sync and the scheduler - one code path, one lock.
fn start_run(
    st: &State,
    spec: &serde_json::Value,
    source: &str,
) -> Result<u64, (&'static str, String)> {
    let toks = spec_to_tokens(spec).map_err(|e| ("400 Bad Request", e))?;
    let parsed = options::parse(&toks).map_err(|e| ("400 Bad Request", format!("{e:?}")))?;
    let missing = options::missing_credentials(&parsed);
    if !missing.is_empty() {
        return Err(("400 Bad Request", format!("missing: {}", missing.join(" "))));
    }
    let cfg = sync::config_from(&parsed);
    let id = {
        let mut n = st.next_id.lock().unwrap();
        *n += 1;
        *n
    };
    {
        let mut runs = st.runs.lock().unwrap();
        runs.insert(
            id,
            Run {
                meta: RunMeta {
                    id,
                    dry: cfg.dry,
                    state: "running".into(),
                    exit: None,
                    started: epoch(),
                    source: source.into(),
                },
                log: String::new(),
            },
        );
    }
    log_event(
        st,
        &format!("run {id} started (dry {}, source {source})", cfg.dry),
    );
    let st2 = st.clone();
    std::thread::spawn(move || {
        let _guard = st2.sync_lock.lock().unwrap(); // serialize syncs
        let mut sink = LogSink {
            runs: st2.runs.clone(),
            id,
        };
        let code = match sync::run(&cfg, &mut sink) {
            Ok(_) => 0,
            Err(e) => {
                // parity with the CLI path: a failed run must end visibly -
                // imapsync's error dump + the class-specific exit line inside
                // the transcript (live dry stack 2026-12-03 showed a silent
                // exit 1 otherwise; the code is 101/102/161/162, not 1)
                crate::report::errors_dump(&mut sink, &e);
                crate::report::exit_line_named(&mut sink, e.code, e.name);
                e.code
            }
        };
        {
            let mut runs = st2.runs.lock().unwrap();
            if let Some(r) = runs.get_mut(&id) {
                r.meta.state = "done".into();
                r.meta.exit = Some(code);
            }
        }
        log_event(&st2, &format!("run {id} finished (exit {code})"));
    });
    Ok(id)
}

fn respond(stream: &mut TcpStream, status: &str, ctype: &str, body: &str) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn respond_cookie(
    stream: &mut TcpStream,
    status: &str,
    ctype: &str,
    body: &str,
    cookie: &str,
    location: Option<&str>,
) -> std::io::Result<()> {
    let loc = match location {
        Some(l) => format!("Location: {l}\r\n"),
        None => String::new(),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nSet-Cookie: {cookie}\r\n{loc}Connection: close\r\n\r\n{body}",
        body.len()
    )
}

fn respond_redirect(stream: &mut TcpStream, url: &str) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 302 Found\r\nLocation: {url}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

/// session cookie attributes: HttpOnly (the wasm app must not read it),
/// SameSite=Lax (the OIDC callback is a top-level cross-site GET), Secure
/// only when a TLS-terminating proxy told us so (X-Forwarded-Proto).
fn session_cookie(sid: &str, headers: &BTreeMap<String, String>) -> String {
    let secure = headers
        .get("x-forwarded-proto")
        .is_some_and(|p| p.trim().eq_ignore_ascii_case("https"));
    let mut c = format!("ismail_session={sid}; Path=/; HttpOnly; SameSite=Lax; Max-Age=28800");
    if secure {
        c.push_str("; Secure");
    }
    c
}

/// minimal percent-decoding for the OIDC callback query
fn url_decode(v: &str) -> String {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() + 1
                && (b[i + 1] as char).is_ascii_hexdigit()
                && (b[i + 2] as char).is_ascii_hexdigit() =>
            {
                let hex = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("00");
                out.push(u8::from_str_radix(hex, 16).unwrap_or(0));
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(feature = "ui")]
fn respond_bytes(
    stream: &mut TcpStream,
    status: &str,
    ctype: &str,
    body: &[u8],
) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)
}

// Embedded Leptos UI (feature ui): the wasm and glue are generated into wasm/
// at build time (see Dockerfile / .gitea/workflows/ci.yml), the loader is
// committed source. No JS source files exist in this repo. The Tabler CSS the
// dashboard is styled with is vendored under static/vendor/ (MIT, see the
// license file there) - a prebuilt stylesheet, no Node toolchain involved.
#[cfg(feature = "ui")]
mod assets {
    pub const LOADER: &str = include_str!("../static/loader.html");
    pub const APP_JS: &str = include_str!("../wasm/ismail_ui.js");
    pub const APP_WASM: &[u8] = include_bytes!("../wasm/ismail_ui_bg.wasm");
    pub const TABLER_CSS: &[u8] = include_bytes!("../static/vendor/tabler.min.css");
    pub const TABLER_THEMES_CSS: &[u8] = include_bytes!("../static/vendor/tabler-themes.min.css");
}

fn serve_static(stream: &mut TcpStream, path: &str) -> std::io::Result<()> {
    #[cfg(not(feature = "ui"))]
    let _ = path;
    #[cfg(feature = "ui")]
    match path {
        "/" | "/index.html" => {
            return respond(stream, "200 OK", "text/html; charset=utf-8", assets::LOADER)
        }
        "/app.js" => {
            return respond(
                stream,
                "200 OK",
                "text/javascript; charset=utf-8",
                assets::APP_JS,
            )
        }
        "/app.wasm" => {
            return respond_bytes(stream, "200 OK", "application/wasm", assets::APP_WASM)
        }
        "/tabler.min.css" => {
            return respond_bytes(
                stream,
                "200 OK",
                "text/css; charset=utf-8",
                assets::TABLER_CSS,
            )
        }
        "/tabler-themes.min.css" => {
            return respond_bytes(
                stream,
                "200 OK",
                "text/css; charset=utf-8",
                assets::TABLER_THEMES_CSS,
            )
        }
        _ => {}
    }
    respond(
        stream,
        "404 Not Found",
        "text/plain",
        "UI not compiled into this build\n",
    )
}

fn handle(mut stream: TcpStream, st: &State) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(());
    }
    let mut parts = line.trim_end().split(' ');
    let (method, path) = match (parts.next(), parts.next()) {
        (Some(m), Some(p)) => (m.to_string(), p.to_string()),
        _ => return Ok(()),
    };
    let mut headers = BTreeMap::new();
    loop {
        let mut h = String::new();
        let n = reader.read_line(&mut h)?;
        if n == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.trim_end().split_once(':') {
            headers.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }
    let mut body = String::new();
    if let Some(cl) = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
    {
        let mut buf = vec![0u8; cl];
        std::io::Read::read_exact(&mut reader, &mut buf)?;
        body = String::from_utf8_lossy(&buf).into_owned();
    }

    // path may carry a query string (OIDC callback); routes match on the bare path
    let query = path
        .split_once('?')
        .map(|(_, q)| q.to_string())
        .unwrap_or_default();
    let path = path.split('?').next().unwrap_or("/").to_string();

    // static UI assets are public (see module docs): the login form is part of
    // the wasm app, and secrets never live in static bytes.
    if method == "GET"
        && matches!(
            path.as_str(),
            "/" | "/index.html"
                | "/app.js"
                | "/app.wasm"
                | "/tabler.min.css"
                | "/tabler-themes.min.css"
        )
    {
        return serve_static(&mut stream, &path);
    }

    // ---- public login endpoints (the UI needs them before authentication)
    if method == "GET" && path == "/api/whoami" {
        let sid = crate::auth::cookie(&headers, "ismail_session").unwrap_or("");
        let user = crate::auth::session_user(&st.sessions, sid);
        // "open": no login *and* no bearer token configured, so the API is open to
        // anyone who can reach the bind address (v0.5 behavior). Reporting
        // authed:false here left the UI stuck on an empty "sign in" card - there
        // was no mechanism to sign in with (v0.7 regression, seen live 2026-12-03).
        let open = !st.auth.enabled() && st.token.is_none();
        let b = format!(
            "{{\"authed\":{},\"oidc\":{},\"classic\":{},\"token\":{},\"open\":{},\"user\":{}}}",
            user.is_some() || open,
            st.auth.oidc.is_some(),
            st.auth.user.is_some(),
            st.token.is_some(),
            open,
            serde_json::to_string(&user.unwrap_or_default())
                .map_err(|_| std::io::Error::other("json"))?,
        );
        return respond(&mut stream, "200 OK", "application/json", &b);
    }
    if method == "POST" && path == "/api/login" {
        let v: serde_json::Value = match serde_json::from_str(&body) {
            Ok(v) => v,
            Err(_) => {
                return respond(
                    &mut stream,
                    "400 Bad Request",
                    "text/plain",
                    "invalid JSON\n",
                )
            }
        };
        let u = v.get("user").and_then(|x| x.as_str()).unwrap_or("");
        let p = v.get("password").and_then(|x| x.as_str()).unwrap_or("");
        if !crate::auth::check_login(&st.auth, u, p) {
            log_event(st, &format!("login failed for {u:?}"));
            return respond(
                &mut stream,
                "401 Unauthorized",
                "text/plain",
                "bad credentials\n",
            );
        }
        let sid = crate::auth::create_session(&st.sessions, u, 8 * 3600);
        log_event(st, &format!("login ok for {u:?}"));
        return respond_cookie(
            &mut stream,
            "200 OK",
            "application/json",
            "{\"ok\":true}",
            &session_cookie(&sid, &headers),
            None,
        );
    }
    if method == "POST" && path == "/api/logout" {
        if let Some(sid) = crate::auth::cookie(&headers, "ismail_session") {
            st.sessions.lock().unwrap().remove(sid);
        }
        return respond_cookie(
            &mut stream,
            "200 OK",
            "application/json",
            "{\"ok\":true}",
            "ismail_session=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax",
            None,
        );
    }
    if method == "GET" && path == "/api/oidc/start" {
        match crate::auth::start_url(&st.auth, &st.oidc_rt) {
            // state is stored server-side in oidc_rt.pending (CSRF check)
            Ok((url, _state)) => return respond_redirect(&mut stream, &url),
            Err(e) => {
                return respond(
                    &mut stream,
                    "502 Bad Gateway",
                    "text/plain",
                    &format!("OIDC start failed: {e}\n"),
                )
            }
        }
    }
    if method == "GET" && path == "/api/oidc/callback" {
        let q: BTreeMap<String, String> = query
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (k.to_string(), url_decode(v)))
            .collect();
        let code = q.get("code").map(String::as_str).unwrap_or("");
        let state = q.get("state").map(String::as_str).unwrap_or("");
        match crate::auth::callback(&st.auth, &st.oidc_rt, code, state) {
            Ok(user) => {
                let sid = crate::auth::create_session(&st.sessions, &user, 8 * 3600);
                // 302 WITHOUT Location (fixed 2026-12-03): the browser got the
                // cookie but never navigated - the OIDC login looked broken.
                return respond_cookie(
                    &mut stream,
                    "302 Found",
                    "text/plain",
                    "",
                    &session_cookie(&sid, &headers),
                    Some("/"),
                );
            }
            Err(e) => {
                return respond(
                    &mut stream,
                    "401 Unauthorized",
                    "text/plain",
                    &format!("OIDC login failed: {e}\n"),
                )
            }
        }
    }

    // ---- authenticated area: valid session cookie OR bearer token
    let cookie_ok = crate::auth::cookie(&headers, "ismail_session")
        .and_then(|sid| crate::auth::session_user(&st.sessions, sid))
        .is_some();
    if !cookie_ok {
        let token_ok = match &st.token {
            Some(tok) => crate::auth::ct_eq(
                headers
                    .get("authorization")
                    .and_then(|a| a.strip_prefix("Bearer "))
                    .unwrap_or(""),
                tok,
            ),
            // no bearer token and no login configured: open API (v0.5 behavior)
            None => !st.auth.enabled(),
        };
        if !token_ok {
            return respond(
                &mut stream,
                "401 Unauthorized",
                "text/plain",
                "not authenticated (bearer token or login required)\n",
            );
        }
    }

    match (method.as_str(), path.as_str()) {
        ("GET", "/api/version") => {
            let b = format!(
                "{{\"version\":\"{VERSION}\",\"contract\":{}}}",
                options::contract().len()
            );
            respond(&mut stream, "200 OK", "application/json", &b)
        }
        ("POST", "/api/sync") => {
            let spec: serde_json::Value = match serde_json::from_str(&body) {
                Ok(v) => v,
                Err(e) => {
                    return respond(
                        &mut stream,
                        "400 Bad Request",
                        "text/plain",
                        &format!("invalid JSON: {e}\n"),
                    )
                }
            };
            match start_run(st, &spec, "api") {
                Ok(id) => respond(
                    &mut stream,
                    "202 Accepted",
                    "application/json",
                    &format!("{{\"run_id\":{id}}}"),
                ),
                Err((code, msg)) => respond(&mut stream, code, "text/plain", &msg),
            }
        }
        ("GET", "/api/schedules") => {
            let list: Vec<String> = st
                .schedules
                .lock()
                .unwrap()
                .values()
                .map(|s| s.to_json().to_string())
                .collect();
            respond(
                &mut stream,
                "200 OK",
                "application/json",
                &format!("[{}]", list.join(",")),
            )
        }
        ("POST", "/api/schedules") => {
            let v: serde_json::Value = match serde_json::from_str(&body) {
                Ok(v) => v,
                Err(e) => {
                    return respond(
                        &mut stream,
                        "400 Bad Request",
                        "text/plain",
                        &format!("invalid JSON: {e}\n"),
                    )
                }
            };
            match sched::Schedule::from_json(&v) {
                Err(e) => respond(&mut stream, "400 Bad Request", "text/plain", &e),
                Ok(mut s) => {
                    let id = {
                        let mut n = st.next_sched.lock().unwrap();
                        *n += 1;
                        *n
                    };
                    s.id = id;
                    if s.name.is_empty() {
                        s.name = format!("schedule {id}");
                    }
                    st.schedules.lock().unwrap().insert(id, s.clone());
                    persist(st);
                    log_event(st, &format!("schedule #{id} added ({})", s.name));
                    respond(
                        &mut stream,
                        "201 Created",
                        "application/json",
                        &s.to_json().to_string(),
                    )
                }
            }
        }
        ("POST", p)
            if p.starts_with("/api/schedules/")
                && p["/api/schedules/".len()..].parse::<u64>().is_ok() =>
        {
            let id = p["/api/schedules/".len()..].parse().unwrap();
            let v: serde_json::Value = match serde_json::from_str(&body) {
                Ok(v) => v,
                Err(e) => {
                    return respond(
                        &mut stream,
                        "400 Bad Request",
                        "text/plain",
                        &format!("invalid JSON: {e}\n"),
                    )
                }
            };
            let mut guard = st.schedules.lock().unwrap();
            match guard.get_mut(&id) {
                None => respond(
                    &mut stream,
                    "404 Not Found",
                    "text/plain",
                    "no such schedule\n",
                ),
                Some(s) => {
                    let mut next = s.clone();
                    if let Some(n) = v.get("name").and_then(Value::as_str) {
                        next.name = n.to_string();
                    }
                    if let Some(sp) = v.get("spec").and_then(Value::as_str) {
                        next.spec = sp.to_string();
                    }
                    if let Some(o) = v.get("options") {
                        next.options = o.clone();
                    }
                    if let Some(e) = v.get("enabled").and_then(Value::as_bool) {
                        next.enabled = e;
                    }
                    if sched::Cron::parse(&next.spec).is_err() {
                        return respond(
                            &mut stream,
                            "400 Bad Request",
                            "text/plain",
                            "bad cron spec",
                        );
                    }
                    *s = next.clone();
                    drop(guard);
                    persist(st);
                    log_event(st, &format!("schedule #{id} updated"));
                    respond(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        &next.to_json().to_string(),
                    )
                }
            }
        }
        ("DELETE", p)
            if p.starts_with("/api/schedules/")
                && p["/api/schedules/".len()..].parse::<u64>().is_ok() =>
        {
            let id = p["/api/schedules/".len()..].parse().unwrap();
            let removed = st.schedules.lock().unwrap().remove(&id).is_some();
            if removed {
                persist(st);
                log_event(st, &format!("schedule #{id} deleted"));
            }
            respond(
                &mut stream,
                if removed { "200 OK" } else { "404 Not Found" },
                "application/json",
                if removed {
                    "{}"
                } else {
                    "\"no such schedule\""
                },
            )
        }
        ("GET", "/api/logs") => {
            let q = st.event_log.lock().unwrap();
            let items: Vec<String> = q
                .iter()
                .map(|l| serde_json::to_string(l).unwrap_or_default())
                .collect();
            respond(
                &mut stream,
                "200 OK",
                "application/json",
                &format!("[{}]", items.join(",")),
            )
        }
        ("GET", "/api/config") => {
            // read-only server info for the Settings page: modes, not secrets.
            let open = !st.auth.enabled() && st.token.is_none();
            let b = format!(
                "{{\"version\":\"{VERSION}\",\"contract\":{},\"listen\":\"{}\",\"sched_file\":\"{}\",\"started\":{},\"uptime\":{},\"runs\":{},\"auth\":{{\"classic\":{},\"oidc\":{},\"token\":{},\"open\":{}}}}}",
                options::contract().len(),
                st.listen,
                st.sched_file,
                st.started,
                epoch().saturating_sub(st.started),
                st.runs.lock().unwrap().len(),
                st.auth.user.is_some(),
                st.auth.oidc.is_some(),
                st.token.is_some(),
                open
            );
            respond(&mut stream, "200 OK", "application/json", &b)
        }
        ("GET", "/api/runs") => {
            let runs = st.runs.lock().unwrap();
            let items: Vec<String> = runs.values().map(|r| {
                format!("{{\"id\":{},\"dry\":{},\"state\":\"{}\",\"exit\":{},\"started\":{},\"source\":\"{}\"}}",
                    r.meta.id, r.meta.dry, r.meta.state,
                    r.meta.exit.map_or("null".into(), |e| e.to_string()), r.meta.started, r.meta.source)
            }).collect();
            respond(
                &mut stream,
                "200 OK",
                "application/json",
                &format!("[{}]", items.join(",")),
            )
        }
        ("GET", p) if p.starts_with("/api/runs/") && p.ends_with("/log") => {
            let id: u64 = match p["/api/runs/".len()..p.len() - 4].parse() {
                Ok(i) => i,
                Err(_) => {
                    return respond(&mut stream, "404 Not Found", "text/plain", "no such run\n")
                }
            };
            let runs = st.runs.lock().unwrap();
            match runs.get(&id) {
                Some(r) => respond(&mut stream, "200 OK", "text/plain; charset=utf-8", &r.log),
                None => respond(&mut stream, "404 Not Found", "text/plain", "no such run\n"),
            }
        }
        _ => respond(&mut stream, "404 Not Found", "text/plain", "not found\n"),
    }
}

/// fmt::Write sink that streams the transcript into the shared run log.
struct LogSink {
    runs: Arc<Mutex<BTreeMap<u64, Run>>>,
    id: u64,
}

impl std::fmt::Write for LogSink {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        if let Ok(mut runs) = self.runs.lock() {
            if let Some(r) = runs.get_mut(&self.id) {
                r.log.push_str(s);
            }
        }
        Ok(())
    }
}

/// One tick per 10 s: any enabled schedule whose cron matches the current
/// local minute and that has not fired this minute yet starts a run.
fn scheduler_loop(st: State) {
    loop {
        std::thread::sleep(std::time::Duration::from_secs(10));
        let now = sched::now_local();
        let minute = now.unix_timestamp() / 60;
        let due: Vec<sched::Schedule> = {
            let mut guard = st.schedules.lock().unwrap();
            let mut due = Vec::new();
            for s in guard.values_mut() {
                if !s.enabled || s.last_fire == minute {
                    continue;
                }
                if let Ok(c) = sched::Cron::parse(&s.spec) {
                    if c.matches(&now) {
                        s.last_fire = minute;
                        due.push(s.clone());
                    }
                }
            }
            if !due.is_empty() {
                drop(guard);
                persist(&st);
            }
            due
        };
        for s in due {
            let _ = start_run(&st, &s.options, &format!("sched:{}", s.id));
        }
    }
}

fn epoch() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn serve(
    listen: &str,
    token: Option<String>,
    sched_file: &str,
    auth: crate::auth::Cfg,
) -> std::io::Result<()> {
    let listener = TcpListener::bind(listen)?;
    println!("iSMAIL API listening on http://{listen} (schedules: {sched_file})");
    serve_on(listener, token, sched_file, auth)
}

pub fn serve_on(
    listener: TcpListener,
    token: Option<String>,
    sched_file: &str,
    auth: crate::auth::Cfg,
) -> std::io::Result<()> {
    let initial: BTreeMap<u64, sched::Schedule> = sched::load(sched_file)
        .into_iter()
        .map(|s| (s.id, s))
        .collect();
    let max_id = initial.keys().copied().max().unwrap_or(0);
    let listen = listener
        .local_addr()
        .map(|a| a.to_string())
        .unwrap_or_else(|_| "unknown".into());
    let st = State {
        runs: Arc::new(Mutex::new(BTreeMap::new())),
        next_id: Arc::new(Mutex::new(0)),
        sync_lock: Arc::new(Mutex::new(())),
        token,
        schedules: Arc::new(Mutex::new(initial)),
        next_sched: Arc::new(Mutex::new(max_id)),
        sched_file: sched_file.to_string(),
        auth,
        sessions: std::sync::Arc::new(std::sync::Mutex::new(BTreeMap::new())),
        oidc_rt: std::sync::Arc::new(std::sync::Mutex::new(crate::auth::OidcRuntime {
            discovery: None,
            jwks: None,
            pending: BTreeMap::new(),
        })),
        event_log: Arc::new(Mutex::new(VecDeque::new())),
        listen: listen.clone(),
        started: epoch(),
    };
    log_event(
        &st,
        &format!("server started on {listen} (schedules: {sched_file})"),
    );
    {
        // scheduler thread: evaluates cron specs in-process (no host crons)
        let st2 = st.clone();
        std::thread::spawn(move || scheduler_loop(st2));
    }
    for conn in listener.incoming() {
        match conn {
            Ok(s) => {
                let st2 = st.clone();
                std::thread::spawn(move || {
                    let _ = handle(s, &st2);
                });
            }
            Err(_) => continue,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn spec_tokens_roundtrip() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"host1":"a","user1":"u","password1":"p","host2":"b","user2":"v","password2":"q",
               "ssl1":true,"dry":true,"exclude":["X","Y"],"port2":993,"foldersizes":false}"#,
        )
        .unwrap();
        let t = spec_to_tokens(&v).unwrap();
        let p = options::parse(&t).expect("must parse");
        assert_eq!(p.values["port2"], "993");
        assert_eq!(p.lists["exclude"], vec!["X", "Y"]);
        assert!(*p.flags.get("dry").unwrap());
        assert!(!*p.flags.get("foldersizes").unwrap()); // false -> --nofoldersizes
        assert!(options::missing_credentials(&p).is_empty());
    }

    #[test]
    fn spec_tokens_rejects_unknown() {
        let v: serde_json::Value = serde_json::from_str(r#"{"bogusflag":true}"#).unwrap();
        assert!(spec_to_tokens(&v).unwrap_err().contains("bogusflag"));
    }

    /// GET, return (Content-Type, Content-Length) - usable for binary bodies.
    #[cfg(feature = "ui")]
    fn head_of(addr: &str, path: &str) -> (String, usize) {
        let mut s = TcpStream::connect(addr).unwrap();
        write!(
            s,
            "GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).unwrap();
        let sep = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&buf[..sep]).into_owned();
        let ctype = head
            .lines()
            .find_map(|l| l.strip_prefix("Content-Type: ").map(|v| v.to_string()))
            .unwrap_or_default();
        let clen = head
            .lines()
            .find_map(|l| {
                l.strip_prefix("Content-Length: ")
                    .and_then(|v| v.trim().parse().ok())
            })
            .unwrap_or(0);
        (ctype, clen)
    }

    fn http_get(addr: &str, path: &str, auth: Option<&str>) -> (u16, String) {
        let mut s = TcpStream::connect(addr).unwrap();
        let auth = auth
            .map(|a| format!("Authorization: Bearer {a}\r\n"))
            .unwrap_or_default();
        write!(
            s,
            "GET {path} HTTP/1.1\r\nHost: x\r\n{auth}Connection: close\r\n\r\n"
        )
        .unwrap();
        let mut buf = String::new();
        s.read_to_string(&mut buf).unwrap();
        let code: u16 = buf[9..12].parse().unwrap();
        (code, buf)
    }

    #[test]
    fn api_endpoints() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            serve_on(
                l,
                Some("sekret".into()),
                "/tmp/ismail-test-sched.json",
                crate::auth::Cfg::default(),
            )
            .unwrap();
        });
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(http_get(&addr, "/api/version", None).0, 401);
        let (code, body) = http_get(&addr, "/api/version", Some("sekret"));
        assert_eq!(code, 200);
        assert!(body.contains(VERSION));
        assert_eq!(http_get(&addr, "/api/runs", Some("sekret")).0, 200);
        // v0.9 dashboard endpoints: event log + read-only server info
        assert_eq!(http_get(&addr, "/api/logs", None).0, 401);
        assert_eq!(http_get(&addr, "/api/config", None).0, 401);
        let (code, logs) = http_get(&addr, "/api/logs", Some("sekret"));
        assert_eq!(code, 200);
        assert!(
            logs.contains("server started"),
            "event log has the boot line"
        );
        let (code, cfg) = http_get(&addr, "/api/config", Some("sekret"));
        assert_eq!(code, 200);
        assert!(cfg.contains(VERSION) && cfg.contains("\"auth\""));
        assert!(
            !cfg.contains("sekret"),
            "/api/config must never carry the token"
        );
        assert_eq!(http_get(&addr, "/api/nope", Some("sekret")).0, 404);
        // static UI is public even when a token is configured (browser loads
        // of app.js/app.wasm carry no bearer header)
        let (code, body) = http_get(&addr, "/", None);
        #[cfg(not(feature = "ui"))]
        let _ = &body;
        #[cfg(feature = "ui")]
        {
            assert_eq!(code, 200);
            assert!(
                body.contains("<title>iSMAIL - operations</title>"),
                "UI served at /"
            );
            // wasm bundle is embedded and served as binary (headers checked -
            // the body is not valid UTF-8, so parse Content-Length/Content-Type)
            let (ctype, clen) = head_of(&addr, "/app.wasm");
            assert_eq!(ctype, "application/wasm");
            assert!(clen > 50_000, "app.wasm embedded ({clen} bytes)");
            let (ctype, clen) = head_of(&addr, "/app.js");
            assert!(
                ctype.starts_with("text/javascript") && clen > 100,
                "glue js embedded"
            );
            // vendored Tabler stylesheet (dashboard theme, v0.8) is embedded too
            let (ctype, clen) = head_of(&addr, "/tabler.min.css");
            assert!(ctype.starts_with("text/css"), "tabler css content-type");
            assert!(clen > 500_000, "tabler.min.css embedded ({clen} bytes)");
            // the tabler-themes add-on carries the switchable palettes (teal
            // primary, mist base, radius scale) the loader's data-bs-* attrs use
            let (ctype, clen) = head_of(&addr, "/tabler-themes.min.css");
            assert!(
                ctype.starts_with("text/css"),
                "tabler-themes css content-type"
            );
            assert!(
                clen > 4_000,
                "tabler-themes.min.css embedded ({clen} bytes)"
            );
            assert!(
                body.contains("/tabler-themes.min.css"),
                "loader links the themes stylesheet"
            );
        }
        #[cfg(not(feature = "ui"))]
        assert_eq!(code, 404, "no UI in --no-default-features build");
    }

    fn http_req(method: &str, addr: &str, path: &str, auth: &str, body: &str) -> (u16, String) {
        let mut s = TcpStream::connect(addr).unwrap();
        write!(s, "{method} {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {auth}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        let mut buf = String::new();
        s.read_to_string(&mut buf).unwrap();
        (buf[9..12].parse().unwrap(), buf)
    }

    #[test]
    fn schedules_crud_and_persist() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let file = format!("/tmp/ismail-sched-test-{}.json", std::process::id());
        let f2 = file.clone();
        std::thread::spawn(move || {
            serve_on(l, Some("sekret".into()), &f2, crate::auth::Cfg::default()).unwrap();
        });
        std::thread::sleep(std::time::Duration::from_millis(100));
        // reject bad cron
        let (c, _) = http_req(
            "POST",
            &addr,
            "/api/schedules",
            "sekret",
            r#"{"name":"x","spec":"99 * * * *","options":{}}"#,
        );
        assert_eq!(c, 400);
        // create valid
        let (c, b) = http_req(
            "POST",
            &addr,
            "/api/schedules",
            "sekret",
            r#"{"name":"nightly","spec":"30 2 * * *","options":{"host1":"a","dry":true}}"#,
        );
        assert_eq!(c, 201);
        assert!(b.contains("nightly"));
        // persisted to disk
        assert!(std::fs::read_to_string(&file).unwrap().contains("nightly"));
        // disable
        let (c, b) = http_req(
            "POST",
            &addr,
            "/api/schedules/1",
            "sekret",
            r#"{"enabled":false}"#,
        );
        assert_eq!(c, 200);
        assert!(b.contains("\"enabled\":false"));
        // delete
        let (c, _) = http_req("DELETE", &addr, "/api/schedules/1", "sekret", "");
        assert_eq!(c, 200);
        let (c, _) = http_req("DELETE", &addr, "/api/schedules/1", "sekret", "");
        assert_eq!(c, 404);
        // the event log recorded the schedule lifecycle (v0.9 Logs page)
        let (c, b) = http_get(&addr, "/api/logs", Some("sekret"));
        assert_eq!(c, 200);
        assert!(b.contains("schedule #1 added") && b.contains("schedule #1 deleted"));
        std::fs::remove_file(&file).ok();
    }

    /// raw request: caller supplies the extra header block verbatim (each line
    /// ending in \r\n); returns (status, full response incl. headers)
    fn raw_request(method: &str, addr: &str, path: &str, hdrs: &str, body: &str) -> (u16, String) {
        let mut s = TcpStream::connect(addr).unwrap();
        write!(
            s,
            "{method} {path} HTTP/1.1\r\nHost: x\r\n{hdrs}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut buf = String::new();
        s.read_to_string(&mut buf).unwrap();
        (buf[9..12].parse().unwrap(), buf)
    }

    #[test]
    fn classic_login_session_flow() {
        let file = format!("/tmp/ismail-sched-auth-{}.json", std::process::id());
        let f2 = file.clone();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let acfg = crate::auth::Cfg {
                user: Some("admin".into()),
                pass: Some("hunter2".into()),
                oidc: None,
            };
            serve_on(l, None, &f2, acfg).unwrap();
        });
        std::thread::sleep(std::time::Duration::from_millis(100));

        // login configured WITHOUT a bearer token: API closed, whoami public
        assert_eq!(http_get(&addr, "/api/runs", None).0, 401);
        let (c, w) = http_get(&addr, "/api/whoami", None);
        assert_eq!(c, 200);
        assert!(w.contains("\"authed\":false") && w.contains("\"classic\":true"));

        // wrong credentials rejected
        let (c, _) = raw_request(
            "POST",
            &addr,
            "/api/login",
            "",
            r#"{"user":"admin","password":"nope"}"#,
        );
        assert_eq!(c, 401);

        // right credentials: HttpOnly session cookie issued
        let (c, resp) = raw_request(
            "POST",
            &addr,
            "/api/login",
            "",
            r#"{"user":"admin","password":"hunter2"}"#,
        );
        assert_eq!(c, 200);
        let cookie = resp
            .lines()
            .find(|h| h.to_lowercase().starts_with("set-cookie: ismail_session="))
            .and_then(|h| h.split('=').nth(1))
            .map(|v| v.split(';').next().unwrap_or("").to_string())
            .expect("Set-Cookie missing");
        assert!(resp.to_lowercase().contains("httponly"));

        // cookie opens the API (query-string routing also works)
        let (c, _) = raw_request(
            "GET",
            &addr,
            "/api/runs",
            &format!("Cookie: ismail_session={cookie}\r\n"),
            "",
        );
        assert_eq!(c, 200);
        let (c, w) = raw_request(
            "GET",
            &addr,
            "/api/whoami",
            &format!("Cookie: ismail_session={cookie}\r\n"),
            "",
        );
        assert_eq!(c, 200);
        assert!(w.contains("\"authed\":true") && w.contains("\"admin\""));

        // logout invalidates the session
        let (c, _) = raw_request(
            "POST",
            &addr,
            "/api/logout",
            &format!("Cookie: ismail_session={cookie}\r\n"),
            "",
        );
        assert_eq!(c, 200);
        let (c, _) = raw_request(
            "GET",
            &addr,
            "/api/runs",
            &format!("Cookie: ismail_session={cookie}\r\n"),
            "",
        );
        assert_eq!(c, 401);
        std::fs::remove_file(&file).ok();
    }

    #[test]
    fn oidc_guardrails() {
        let file = format!("/tmp/ismail-sched-oidc-{}.json", std::process::id());
        let f2 = file.clone();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let acfg = crate::auth::Cfg {
                user: None,
                pass: None,
                oidc: Some(crate::auth::OidcCfg {
                    issuer: "https://idp.invalid/realms/r".into(),
                    client_id: "ismail".into(),
                    client_secret: "s".into(),
                    redirect: "http://x.invalid/api/oidc/callback".into(),
                    allow_emails: None,
                }),
            };
            serve_on(l, None, &f2, acfg).unwrap();
        });
        std::thread::sleep(std::time::Duration::from_millis(100));

        // classic login unavailable in OIDC-only mode
        let (c, _) = raw_request(
            "POST",
            &addr,
            "/api/login",
            "",
            r#"{"user":"admin","password":"anything"}"#,
        );
        assert_eq!(c, 401);

        // unknown/expired CSRF state rejected before any network use
        let (c, b) = raw_request("GET", &addr, "/api/oidc/callback?code=x&state=nope", "", "");
        assert_eq!(c, 401);
        assert!(b.contains("state"));

        // whoami advertises oidc, no classic form
        let (c, w) = http_get(&addr, "/api/whoami", None);
        assert_eq!(c, 200);
        assert!(w.contains("\"oidc\":true") && w.contains("\"classic\":false"));
        std::fs::remove_file(&file).ok();
    }

    /// v0.7 UI regression guard: with neither a login nor a bearer token the API
    /// is open, so whoami must report authed (open:true) - otherwise the wasm app
    /// shows an empty "sign in" card with no usable mechanism (seen live in the
    /// browser, 2026-12-03). Token-only servers stay closed to the browser and
    /// must not claim authed.
    #[test]
    fn open_mode_and_token_only_whoami() {
        let f1 = format!("/tmp/ismail-sched-open-{}.json", std::process::id());
        let f1srv = f1.clone();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            serve_on(l, None, &f1srv, crate::auth::Cfg::default()).unwrap();
        });
        std::thread::sleep(std::time::Duration::from_millis(100));

        let (c, w) = http_get(&addr, "/api/whoami", None);
        assert_eq!(c, 200);
        assert!(
            w.contains("\"authed\":true") && w.contains("\"open\":true"),
            "open server: {w}"
        );
        // the open API stays open (v0.5 behavior) - the UI and the CLI agree
        assert_eq!(http_get(&addr, "/api/version", None).0, 200);
        std::fs::remove_file(&f1).ok();

        let f2 = format!("/tmp/ismail-sched-tokonly-{}.json", std::process::id());
        let f2srv = f2.clone();
        let l2 = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr2 = l2.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            serve_on(l2, Some("tok".into()), &f2srv, crate::auth::Cfg::default()).unwrap();
        });
        std::thread::sleep(std::time::Duration::from_millis(100));

        let (c, w) = http_get(&addr2, "/api/whoami", None);
        assert_eq!(c, 200);
        assert!(
            w.contains("\"authed\":false")
                && w.contains("\"open\":false")
                && w.contains("\"token\":true"),
            "token-only server: {w}"
        );
        assert_eq!(http_get(&addr2, "/api/version", None).0, 401);
        assert_eq!(http_get(&addr2, "/api/version", Some("tok")).0, 200);
        std::fs::remove_file(&f2).ok();
    }
}

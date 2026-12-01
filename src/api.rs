//! Phase 7: web API. Hand-rolled HTTP/1.1 (std only) - the fat-image goal is
//! one static binary, no async runtime. The API surface IS the CLI contract:
//! POST /api/sync takes the same options as command line flags.
//!
//! Endpoints:
//!   GET  /api/version          -> {"version":..., "contract": N}
//!   POST /api/sync             -> {"run_id":N}   body = {"host1":"...", "dry":true, ...}
//!   GET  /api/runs             -> run summaries
//!   GET  /api/runs/<id>/log    -> full transcript (text/plain, grows while running)
//! Auth: optional bearer token (--apitoken / --apitokenfile). Bind to 127.0.0.1
//! by default; expose via reverse proxy with TLS.

use crate::{options, sync, VERSION};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct RunMeta {
    pub id: u64,
    pub dry: bool,
    pub state: String, // queued | running | done
    pub exit: Option<i32>,
    pub started: u64,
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
                    other @ (serde_json::Value::Number(_) | serde_json::Value::Bool(_)) => other.to_string(),
                    _ => return Err(format!("--{name} needs a scalar value")),
                };
                toks.push(format!("--{name}"));
                toks.push(s);
            }
        }
    }
    Ok(toks)
}

fn respond(stream: &mut TcpStream, status: &str, ctype: &str, body: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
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
    if let Some(cl) = headers.get("content-length").and_then(|v| v.parse::<usize>().ok()) {
        let mut buf = vec![0u8; cl];
        std::io::Read::read_exact(&mut reader, &mut buf)?;
        body = String::from_utf8_lossy(&buf).into_owned();
    }

    if let Some(tok) = &st.token {
        let given = headers
            .get("authorization")
            .and_then(|a| a.strip_prefix("Bearer "))
            .unwrap_or("");
        if given != tok {
            return Ok(respond(&mut stream, "401 Unauthorized", "text/plain", "bad or missing bearer token\n"));
        }
    }

    match (method.as_str(), path.as_str()) {
        ("GET", "/api/version") => {
            let b = format!("{{\"version\":\"{VERSION}\",\"contract\":{}}}", options::contract().len());
            Ok(respond(&mut stream, "200 OK", "application/json", &b))
        }
        ("POST", "/api/sync") => {
            let spec: serde_json::Value = match serde_json::from_str(&body) {
                Ok(v) => v,
                Err(e) => return Ok(respond(&mut stream, "400 Bad Request", "text/plain", &format!("invalid JSON: {e}\n"))),
            };
            let toks = match spec_to_tokens(&spec) {
                Ok(t) => t,
                Err(e) => return Ok(respond(&mut stream, "400 Bad Request", "text/plain", &e)),
            };
            let parsed = match options::parse(&toks) {
                Ok(p) => p,
                Err(e) => return Ok(respond(&mut stream, "400 Bad Request", "text/plain", &format!("{e:?}"))),
            };
            let missing = options::missing_credentials(&parsed);
            if !missing.is_empty() {
                return Ok(respond(&mut stream, "400 Bad Request", "text/plain", &format!("missing: {}", missing.join(" "))));
            }
            let cfg = sync::config_from(&parsed);
            let id = {
                let mut n = st.next_id.lock().unwrap();
                *n += 1;
                *n
            };
            {
                let mut runs = st.runs.lock().unwrap();
                runs.insert(id, Run {
                    meta: RunMeta { id, dry: cfg.dry, state: "running".into(), exit: None, started: epoch() },
                    log: String::new(),
                });
            }
            let st2 = st.clone();
            std::thread::spawn(move || {
                let _guard = st2.sync_lock.lock().unwrap(); // serialize syncs
                let mut sink = LogSink { runs: st2.runs.clone(), id };
                let code = match sync::run(&cfg, &mut sink) {
                    Ok(_) => 0,
                    Err(_) => 1,
                };
                let mut runs = st2.runs.lock().unwrap();
                if let Some(r) = runs.get_mut(&id) {
                    r.meta.state = "done".into();
                    r.meta.exit = Some(code);
                }
            });
            Ok(respond(&mut stream, "202 Accepted", "application/json", &format!("{{\"run_id\":{id}}}")))
        }
        ("GET", "/api/runs") => {
            let runs = st.runs.lock().unwrap();
            let items: Vec<String> = runs.values().map(|r| {
                format!("{{\"id\":{},\"dry\":{},\"state\":\"{}\",\"exit\":{},\"started\":{}}}",
                    r.meta.id, r.meta.dry, r.meta.state,
                    r.meta.exit.map_or("null".into(), |e| e.to_string()), r.meta.started)
            }).collect();
            Ok(respond(&mut stream, "200 OK", "application/json", &format!("[{}]", items.join(","))))
        }
        ("GET", p) if p.starts_with("/api/runs/") && p.ends_with("/log") => {
            let id: u64 = match p["/api/runs/".len()..p.len() - 4].parse() {
                Ok(i) => i,
                Err(_) => return Ok(respond(&mut stream, "404 Not Found", "text/plain", "no such run\n")),
            };
            let runs = st.runs.lock().unwrap();
            match runs.get(&id) {
                Some(r) => Ok(respond(&mut stream, "200 OK", "text/plain; charset=utf-8", &r.log)),
                None => Ok(respond(&mut stream, "404 Not Found", "text/plain", "no such run\n")),
            }
        }
        _ => Ok(respond(&mut stream, "404 Not Found", "text/plain", "not found\n")),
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

fn epoch() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn serve(listen: &str, token: Option<String>) -> std::io::Result<()> {
    let listener = TcpListener::bind(listen)?;
    println!("iSMAIL API listening on http://{listen}");
    serve_on(listener, token)
}

pub fn serve_on(listener: TcpListener, token: Option<String>) -> std::io::Result<()> {
    let st = State {
        runs: Arc::new(Mutex::new(BTreeMap::new())),
        next_id: Arc::new(Mutex::new(0)),
        sync_lock: Arc::new(Mutex::new(())),
        token,
    };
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

    #[test]
    fn spec_tokens_roundtrip() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"host1":"a","user1":"u","password1":"p","host2":"b","user2":"v","password2":"q",
               "ssl1":true,"dry":true,"exclude":["X","Y"],"port2":993,"foldersizes":false}"#
        ).unwrap();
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

    fn http_get(addr: &str, path: &str, auth: Option<&str>) -> (u16, String) {
        let mut s = TcpStream::connect(addr).unwrap();
        let auth = auth.map(|a| format!("Authorization: Bearer {a}\r\n")).unwrap_or_default();
        write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n{auth}Connection: close\r\n\r\n").unwrap();
        let mut buf = String::new();
        s.read_to_string(&mut buf).unwrap();
        let code: u16 = buf[9..12].parse().unwrap();
        (code, buf)
    }

    #[test]
    fn api_endpoints() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        std::thread::spawn(move || { serve_on(l, Some("sekret".into())).unwrap(); });
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(http_get(&addr, "/api/version", None).0, 401);
        let (code, body) = http_get(&addr, "/api/version", Some("sekret"));
        assert_eq!(code, 200);
        assert!(body.contains(VERSION));
        assert_eq!(http_get(&addr, "/api/runs", Some("sekret")).0, 200);
        assert_eq!(http_get(&addr, "/api/nope", Some("sekret")).0, 404);
    }
}

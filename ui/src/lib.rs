//! iSMAIL operations UI - Leptos CSR, compiled to web assembly and embedded
//! into the ismail binary. There is no JavaScript source: the whole front end
//! is Rust. It speaks the same JSON API the CLI contract is mirrored on
//! (src/api.rs): version, ad-hoc sync, runs + live transcripts, schedules.
//!
//! Auth model (v0.7): the static assets (loader/app.js/app.wasm) and
//! /api/whoami + /api/login are public; everything else under /api/ needs a
//! login session cookie (classic username/password or OIDC - both configured
//! server-side) or the API bearer token. The app asks /api/whoami on load and
//! shows the login view when the session is missing or expired. With neither a
//! login nor a token configured the server is open: whoami reports open:true
//! and the app renders straight away.
//!
//! Styling (v0.8): the markup uses the classes of the vendored Tabler 1.8.1
//! stylesheet (static/vendor/tabler.min.css, MIT - served at /tabler.min.css,
//! dark mode forced in loader.html). No Tabler/Bootstrap JS is loaded; all
//! interactivity stays in Leptos.

use gloo_net::http::Request;
use leptos::either::Either;
use leptos::html::{Input, Pre, Textarea};
use leptos::mount::mount_to_body;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(start)]
pub fn main() {
    mount_to_body(App);
}

// ---------- API types (mirroring src/api.rs JSON shapes) ----------

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Run {
    id: u64,
    dry: bool,
    state: String,
    #[serde(default)]
    exit: Option<i32>,
    started: u64,
    source: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Sched {
    id: u64,
    name: String,
    spec: String,
    enabled: bool,
    last_fire: i64,
}

/// Shared state, provided by App to all sections.
#[derive(Clone, Copy)]
struct Api {
    authed: RwSignal<bool>,
    me: RwSignal<String>,
    classic_on: RwSignal<bool>,
    oidc_on: RwSignal<bool>,
    /// no login and no API token configured: the server is open, so the header
    /// must not offer a logout that would just strand the user on the login view
    open_on: RwSignal<bool>,
    runs: RwSignal<Vec<Run>>,
    schedules: RwSignal<Vec<Sched>>,
    log_open: RwSignal<Option<u64>>,
    log_text: RwSignal<String>,
}

// ---------- helpers ----------

/// fetch helper: same-origin cookies (the session) ride along automatically;
/// no Authorization header is sent anymore.
async fn api_text(method: &str, path: &str, body: Option<Value>) -> Result<String, String> {
    let req = match method {
        "POST" => Request::post(path),
        "DELETE" => Request::delete(path),
        _ => Request::get(path),
    };
    let res = match body {
        Some(b) => req
            .header("Content-Type", "application/json")
            .json(&b)
            .map_err(|e| e.to_string())?
            .send()
            .await
            .map_err(|e| e.to_string())?,
        None => req.send().await.map_err(|e| e.to_string())?,
    };
    let status = res.status();
    let text = res.text().await.map_err(|e| e.to_string())?;
    if status >= 400 {
        if status == 401 {
            return Err("not logged in".into());
        }
        return Err(if text.trim().is_empty() {
            format!("HTTP {status}")
        } else {
            text.trim().to_string()
        });
    }
    Ok(text)
}

async fn api_json<T: serde::de::DeserializeOwned>(
    method: &str,
    path: &str,
    body: Option<Value>,
) -> Result<T, String> {
    let t = api_text(method, path, body).await?;
    serde_json::from_str(&t).map_err(|e| format!("bad JSON from {path}: {e}"))
}

async fn refresh_runs(a: Api) {
    match api_json::<Vec<Run>>("GET", "/api/runs", None).await {
        Ok(r) => a.runs.set(r),
        Err(e) => {
            if e == "not logged in" {
                a.authed.set(false);
            }
            web_sys::console::log_1(&format!("refresh_runs ERR: {e}").into());
        }
    }
}

async fn refresh_schedules(a: Api) {
    match api_json::<Vec<Sched>>("GET", "/api/schedules", None).await {
        Ok(s) => a.schedules.set(s),
        Err(e) => {
            if e == "not logged in" {
                a.authed.set(false);
            }
        }
    }
}

fn val(r: &NodeRef<Input>) -> String {
    r.get()
        .map(|e| e.value().trim().to_string())
        .unwrap_or_default()
}

fn fmt_ts(secs: i64) -> String {
    js_sys::Date::new(&JsValue::from_f64(secs as f64 * 1000.0))
        .to_string()
        .into()
}

/// Tabler badge background for a run's state (v0.8 dashboard styling).
fn st_badge(r: &Run) -> &'static str {
    if r.state != "done" {
        "bg-yellow-lt"
    } else if r.exit == Some(0) {
        "bg-success-lt"
    } else {
        "bg-danger-lt"
    }
}

// ---------- components ----------

#[component]
pub fn App() -> impl IntoView {
    let api = Api {
        authed: RwSignal::new(false),
        me: RwSignal::new(String::new()),
        classic_on: RwSignal::new(false),
        oidc_on: RwSignal::new(false),
        open_on: RwSignal::new(false),
        runs: RwSignal::new(vec![]),
        schedules: RwSignal::new(vec![]),
        log_open: RwSignal::new(None),
        log_text: RwSignal::new(String::new()),
    };
    provide_context(api);
    {
        // public endpoint: tells us which login mechanisms exist and whether
        // this browser already holds a valid session cookie
        let a = api;
        spawn_local(async move {
            if let Ok(w) = api_json::<Value>("GET", "/api/whoami", None).await {
                a.authed
                    .set(w.get("authed").and_then(Value::as_bool).unwrap_or(false));
                a.classic_on
                    .set(w.get("classic").and_then(Value::as_bool).unwrap_or(false));
                a.oidc_on
                    .set(w.get("oidc").and_then(Value::as_bool).unwrap_or(false));
                a.open_on
                    .set(w.get("open").and_then(Value::as_bool).unwrap_or(false));
                a.me.set(
                    w.get("user")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                );
            }
        });
    }
    view! {
        <div class="page">
            <div class="page-wrapper">
                <Header/>
                <div class="page-body">
                    <div class="container-xl">
                        <Show
                            when=move || api.authed.get()
                            fallback=move || view! { <LoginView/> }
                        >
                            <StatsRow/>
                            <SyncSection/>
                            <SchedSection/>
                            <RunsSection/>
                        </Show>
                    </div>
                </div>
            </div>
        </div>
    }
}

/// v0.8 dashboard stat cards: derived from the same signals the tables render,
/// so the 15 s run poll refreshes them too (no extra requests).
#[component]
fn StatsRow() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    view! {
        <div class="row row-cards mb-3">
            <div class="col-sm-6 col-lg-3">
                <div class="card">
                    <div class="card-body">
                        <div class="subheader">"runs total"</div>
                        <div class="h1 mb-0 mt-1">{move || a.runs.get().len()}</div>
                    </div>
                </div>
            </div>
            <div class="col-sm-6 col-lg-3">
                <div class="card">
                    <div class="card-body">
                        <div class="subheader">"succeeded"</div>
                        <div class="h1 mb-0 mt-1 text-success">
                            {move || a.runs.get().iter().filter(|r| r.state == "done" && r.exit == Some(0)).count()}
                        </div>
                    </div>
                </div>
            </div>
            <div class="col-sm-6 col-lg-3">
                <div class="card">
                    <div class="card-body">
                        <div class="subheader">"failed / running"</div>
                        <div class="h1 mb-0 mt-1">
                            <span class="text-danger">
                                {move || a.runs.get().iter().filter(|r| r.state == "done" && r.exit != Some(0)).count()}
                            </span>
                            <span class="text-muted">" / "</span>
                            <span class="text-yellow">
                                {move || a.runs.get().iter().filter(|r| r.state != "done").count()}
                            </span>
                        </div>
                    </div>
                </div>
            </div>
            <div class="col-sm-6 col-lg-3">
                <div class="card">
                    <div class="card-body">
                        <div class="subheader">"schedules enabled"</div>
                        <div class="h1 mb-0 mt-1">
                            {move || {
                                let s = a.schedules.get();
                                let en = s.iter().filter(|x| x.enabled).count();
                                format!("{en} / {}", s.len())
                            }}
                        </div>
                    </div>
                </div>
            </div>
        </div>
    }
}

/// classic login: read the (uncontrolled) inputs, POST /api/login, flip to the
/// app on success. Used by both the button click and the Enter key.
fn do_login(a: Api, u: &NodeRef<Input>, p: &NodeRef<Input>, msg: RwSignal<String>) {
    let user = val(u);
    let pass = p.get().map(|e| e.value()).unwrap_or_default();
    msg.set("signing in...".into());
    spawn_local(async move {
        match api_json::<Value>(
            "POST",
            "/api/login",
            Some(json!({"user": user.clone(), "password": pass})),
        )
        .await
        {
            Ok(_) => {
                a.me.set(user);
                a.authed.set(true);
                refresh_runs(a).await;
                refresh_schedules(a).await;
            }
            Err(e) => msg.set(e),
        }
    });
}

#[component]
fn LoginView() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    let (u, p) = (NodeRef::<Input>::new(), NodeRef::<Input>::new());
    let msg = RwSignal::new(String::new());
    view! {
        <div class="row justify-content-center">
            <div class="col col-md-8 col-lg-5">
                <div class="card">
                    <div class="card-body">
                        <h2 class="card-title">"Sign in"</h2>
                        {move || if a.classic_on.get() {
                                Either::Left(view! {
                                    <div class="mb-3">
                                        <label class="form-label">"username"</label>
                                        <input class="form-control" node_ref=u placeholder="username" prop:autocomplete="username"/>
                                    </div>
                                    <div class="mb-3">
                                        <label class="form-label">"password"</label>
                                        <input
                                            class="form-control"
                                            type="password"
                                            node_ref=p
                                            placeholder="password"
                                            prop:autocomplete="current-password"
                                            on:keydown=move |ev| {
                                                if ev.key() == "Enter" {
                                                    do_login(a, &u, &p, msg);
                                                }
                                            }
                                        />
                                    </div>
                                    <button class="btn btn-primary w-100" on:click=move |_| do_login(a, &u, &p, msg)>"login"</button>
                                })
                            } else {
                                Either::Right(view! { <div/> })
                            }}
                        {move || if a.oidc_on.get() {
                            Either::Left(view! {
                                <a href="/api/oidc/start" class="btn btn-azure w-100 mt-2">
                                    "sign in with the identity provider"
                                </a>
                            })
                        } else {
                            Either::Right(view! { <div/> })
                        }}
                        // neither form available: almost always a plain --serve without
                        // login flags (or a token-only server the browser can't use), so
                        // say so instead of leaving an empty card
                        {move || if !a.classic_on.get() && !a.oidc_on.get() {
                            Either::Left(view! {
                                <div class="alert alert-info mb-0">
                                    "No UI login is configured on this server. Start it with "
                                    <code>"--authuser <u> --authpassfile <f>"</code>
                                    " or the OIDC flags. A bearer token ("
                                    <code>"--apitoken"</code>
                                    ") authenticates scripts only - a browser cannot send it."
                                </div>
                            })
                        } else {
                            Either::Right(view! { <div/> })
                        }}
                        <div class="text-muted mt-3">{move || msg.get()}</div>
                    </div>
                </div>
            </div>
        </div>
    }
}

#[component]
fn Header() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    let ver = RwSignal::new("operations".to_string());
    let do_logout = move |_| {
        spawn_local(async move {
            let _ = api_text("POST", "/api/logout", None).await;
            a.authed.set(false);
            a.me.set(String::new());
        });
    };
    {
        // /api/version is a protected endpoint - refetch whenever the session
        // state flips (login/logout), not only once at startup
        Effect::new(move |_| {
            if !a.authed.get() {
                return; // unauthenticated: /api/version would only 401
            }
            spawn_local(async move {
                if let Ok(v) = api_json::<Value>("GET", "/api/version", None).await {
                    if let Some(vv) = v.get("version").and_then(Value::as_str) {
                        ver.set(format!("v{vv}"));
                    }
                }
            });
        });
    }
    view! {
        <header class="navbar navbar-expand-md d-print-none">
            <div class="container-xl">
                <h1 class="navbar-brand mb-0 h1">
                    "iSMAIL"
                    <span class="badge bg-blue-lt ms-2 align-middle">{move || ver.get()}</span>
                </h1>
                <div class="navbar-nav flex-row order-md-last">
                    <div class="d-flex align-items-center gap-2">
                        {move || if a.authed.get() {
                            Either::Left(view! {
                                <span class="text-muted">{move || if a.open_on.get() { "open - no login".to_string() } else { a.me.get() }}</span>
                                {move || if a.open_on.get() {
                                    Either::Right(view! { <span/> })
                                } else {
                                    Either::Left(view! {
                                        <button class="btn btn-ghost-secondary btn-sm" on:click=do_logout>"logout"</button>
                                    })
                                }}
                            })
                        } else {
                            Either::Right(view! { <span/> })
                        }}
                    </div>
                </div>
            </div>
        </header>
    }
}

#[component]
fn SyncSection() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    // text/textarea refs (uncontrolled, read on submit)
    let (h1, p1, u1, w1) = (
        NodeRef::<Input>::new(),
        NodeRef::<Input>::new(),
        NodeRef::<Input>::new(),
        NodeRef::<Input>::new(),
    );
    let (h2, p2, u2, w2) = (
        NodeRef::<Input>::new(),
        NodeRef::<Input>::new(),
        NodeRef::<Input>::new(),
        NodeRef::<Input>::new(),
    );
    let extra = NodeRef::<Textarea>::new();
    // checkbox defaults mirror the old form
    let ssl1 = RwSignal::new(true);
    let ssl2 = RwSignal::new(true);
    let gmail1 = RwSignal::new(false);
    let gmail2 = RwSignal::new(false);
    let dry = RwSignal::new(true);
    let sid = RwSignal::new(true);
    let nfs = RwSignal::new(true);
    let del1 = RwSignal::new(false);
    let msg = RwSignal::new(String::new());
    let bad = RwSignal::new(false);

    let start = move |_| {
        msg.set(String::new());
        bad.set(false);
        let mut s = Map::new();
        for (k, r) in [
            ("host1", &h1),
            ("user1", &u1),
            ("password1", &w1),
            ("host2", &h2),
            ("user2", &u2),
            ("password2", &w2),
        ] {
            let v = val(r);
            if !v.is_empty() {
                s.insert(k.into(), json!(v));
            }
        }
        for (k, r) in [("port1", &p1), ("port2", &p2)] {
            if let Ok(n) = val(r).parse::<u32>() {
                s.insert(k.into(), json!(n));
            }
        }
        s.insert("ssl1".into(), json!(ssl1.get()));
        s.insert("ssl2".into(), json!(ssl2.get()));
        if gmail1.get() {
            s.insert("gmail1".into(), json!(true));
        }
        if gmail2.get() {
            s.insert("gmail2".into(), json!(true));
        }
        if dry.get() {
            s.insert("dry".into(), json!(true));
        }
        if sid.get() {
            s.insert("syncinternaldates".into(), json!(true));
        }
        if nfs.get() {
            s.insert("nofoldersizes".into(), json!(true));
        }
        if del1.get() {
            s.insert("delete1".into(), json!(true));
        }
        // raw JSON extras merge over the form (any CLI flag)
        let raw = extra.get().map(|e| e.value()).unwrap_or_default();
        let raw = raw.trim().to_string();
        if !raw.is_empty() {
            match serde_json::from_str::<Value>(&raw) {
                Ok(Value::Object(m)) => s.extend(m),
                Ok(_) => {
                    msg.set("extras must be a JSON object".into());
                    bad.set(true);
                    return;
                }
                Err(e) => {
                    msg.set(format!("extras: {e}"));
                    bad.set(true);
                    return;
                }
            }
        }
        spawn_local(async move {
            match api_json::<Value>("POST", "/api/sync", Some(Value::Object(s))).await {
                Ok(v) => {
                    msg.set(format!(
                        "started run {}",
                        v.get("run_id").cloned().unwrap_or(Value::Null)
                    ));
                    refresh_runs(a).await;
                }
                Err(e) => {
                    msg.set(e);
                    bad.set(true);
                }
            }
        });
    };

    view! {
        <div class="card mb-3">
            <div class="card-header">
                <h2 class="card-title">"Ad-hoc sync"</h2>
            </div>
            <div class="card-body">
                <div class="row g-4">
                    <div class="col-md-6">
                        <h3 class="h6 text-uppercase text-muted mb-2">"source (host1)"</h3>
                        <div class="row g-2">
                            <div class="col-8 mb-2">
                                <label class="form-label">"host1"</label>
                                <input class="form-control" node_ref=h1/>
                            </div>
                            <div class="col-4 mb-2">
                                <label class="form-label">"port1"</label>
                                <input class="form-control" node_ref=p1 placeholder="993"/>
                            </div>
                            <div class="col-6 mb-2">
                                <label class="form-label">"user1"</label>
                                <input class="form-control" node_ref=u1/>
                            </div>
                            <div class="col-6 mb-2">
                                <label class="form-label">"password1"</label>
                                <input class="form-control" node_ref=w1 type="password"/>
                            </div>
                        </div>
                        <div class="d-flex gap-3 mt-2">
                            <label class="form-check">
                                <input class="form-check-input" type="checkbox" checked=move || ssl1.get() on:change=move |ev| ssl1.set(event_target_checked(&ev))/>
                                <span class="form-check-label">"ssl1"</span>
                            </label>
                            <label class="form-check">
                                <input class="form-check-input" type="checkbox" on:change=move |ev| gmail1.set(event_target_checked(&ev))/>
                                <span class="form-check-label">"gmail1"</span>
                            </label>
                        </div>
                    </div>
                    <div class="col-md-6">
                        <h3 class="h6 text-uppercase text-muted mb-2">"destination (host2)"</h3>
                        <div class="row g-2">
                            <div class="col-8 mb-2">
                                <label class="form-label">"host2"</label>
                                <input class="form-control" node_ref=h2/>
                            </div>
                            <div class="col-4 mb-2">
                                <label class="form-label">"port2"</label>
                                <input class="form-control" node_ref=p2 placeholder="993"/>
                            </div>
                            <div class="col-6 mb-2">
                                <label class="form-label">"user2"</label>
                                <input class="form-control" node_ref=u2/>
                            </div>
                            <div class="col-6 mb-2">
                                <label class="form-label">"password2"</label>
                                <input class="form-control" node_ref=w2 type="password"/>
                            </div>
                        </div>
                        <div class="d-flex gap-3 mt-2">
                            <label class="form-check">
                                <input class="form-check-input" type="checkbox" checked=move || ssl2.get() on:change=move |ev| ssl2.set(event_target_checked(&ev))/>
                                <span class="form-check-label">"ssl2"</span>
                            </label>
                            <label class="form-check">
                                <input class="form-check-input" type="checkbox" on:change=move |ev| gmail2.set(event_target_checked(&ev))/>
                                <span class="form-check-label">"gmail2"</span>
                            </label>
                        </div>
                    </div>
                </div>
                <div class="d-flex flex-wrap gap-3 mt-4">
                    <label class="form-check">
                        <input class="form-check-input" type="checkbox" checked=move || dry.get() on:change=move |ev| dry.set(event_target_checked(&ev))/>
                        <span class="form-check-label">"dry"</span>
                    </label>
                    <label class="form-check">
                        <input class="form-check-input" type="checkbox" checked=move || sid.get() on:change=move |ev| sid.set(event_target_checked(&ev))/>
                        <span class="form-check-label">"syncinternaldates"</span>
                    </label>
                    <label class="form-check">
                        <input class="form-check-input" type="checkbox" checked=move || nfs.get() on:change=move |ev| nfs.set(event_target_checked(&ev))/>
                        <span class="form-check-label">"nofoldersizes"</span>
                    </label>
                    <label class="form-check">
                        <input class="form-check-input" type="checkbox" on:change=move |ev| del1.set(event_target_checked(&ev))/>
                        <span class="form-check-label text-danger">"delete1 (dangerous)"</span>
                    </label>
                </div>
                <label class="form-label mt-3">
                    "extra options (raw JSON, merged over the form - any CLI flag, e.g. "
                    <code>"{\"exclude\":[\"m{Werbung}\"]}"</code>
                    ")"
                </label>
                <textarea class="form-control mono" node_ref=extra placeholder="{}"></textarea>
                <div class="d-flex align-items-center gap-3 mt-3">
                    <button class="btn btn-primary" on:click=start>"Start run"</button>
                    <span class=move || if bad.get() { "text-danger" } else { "text-muted" }>{move || msg.get()}</span>
                </div>
            </div>
        </div>
    }
}

#[component]
fn SchedSection() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    let sname = NodeRef::<Input>::new();
    let sspec = NodeRef::<Input>::new();
    let sopts = NodeRef::<Textarea>::new();
    let msg = RwSignal::new(String::new());
    let bad = RwSignal::new(false);

    spawn_local(refresh_schedules(a));

    let add = move |_| {
        msg.set(String::new());
        bad.set(false);
        let raw = sopts.get().map(|e| e.value()).unwrap_or_default();
        let opts: Value = match serde_json::from_str(if raw.trim().is_empty() {
            "{}"
        } else {
            raw.trim()
        }) {
            Ok(v) => v,
            Err(e) => {
                msg.set(format!("options: {e}"));
                bad.set(true);
                return;
            }
        };
        let body = json!({ "name": val(&sname), "spec": val(&sspec), "options": opts });
        spawn_local(async move {
            match api_text("POST", "/api/schedules", Some(body)).await {
                Ok(_) => {
                    msg.set("added".into());
                    refresh_schedules(a).await;
                }
                Err(e) => {
                    msg.set(e);
                    bad.set(true);
                }
            }
        });
    };

    view! {
        <div class="card mb-3">
            <div class="card-header">
                <h2 class="card-title">"Schedules"</h2>
                <div class="card-subtitle">
                    "cron: min hour dom mon dow, local time - evaluated in-process, no host crons"
                </div>
            </div>
            <div class="table-responsive">
                <table class="table card-table table-vcenter">
                    <thead><tr><th>"id"</th><th>"name"</th><th>"spec"</th><th>"enabled"</th><th>"last fire"</th><th></th></tr></thead>
                    <tbody>
                        {move || if a.schedules.get().is_empty() {
                            Either::Left(view! {
                                <tr><td colspan="6" class="text-muted">"no schedules yet - add one below"</td></tr>
                            })
                        } else {
                            Either::Right(view! {
                                <For
                                    each=move || a.schedules.get()
                                    key=move |s| (s.id, s.name.clone(), s.spec.clone(), s.enabled, s.last_fire)
                                    children=move |s| {
                                        let (id, enabled) = (s.id, s.enabled);
                                        let a2 = a;
                                        let toggle = move |_| {
                                            spawn_local(async move {
                                                let _ = api_text("POST", &format!("/api/schedules/{id}"), Some(json!({"enabled": !enabled}))).await;
                                                refresh_schedules(a2).await;
                                            });
                                        };
                                        let del = move |_| {
                                            let ok = web_sys::window()
                                                .and_then(|w| w.confirm_with_message(&format!("delete schedule {id}?")).ok())
                                                .unwrap_or(false);
                                            if !ok { return; }
                                            spawn_local(async move {
                                                let _ = api_text("DELETE", &format!("/api/schedules/{id}"), None).await;
                                                refresh_schedules(a2).await;
                                            });
                                        };
                                        view! {
                                            <tr>
                                                <td>{id}</td>
                                                <td>{s.name.clone()}</td>
                                                <td><code>{s.spec.clone()}</code></td>
                                                <td>
                                                    <span class=format!("badge {}", if enabled { "bg-success-lt" } else { "bg-secondary-lt" })>
                                                        {if enabled { "enabled" } else { "paused" }}
                                                    </span>
                                                </td>
                                                <td>{if s.last_fire > 0 { fmt_ts(s.last_fire * 60) } else { "-".into() }}</td>
                                                <td class="text-end">
                                                    <button class="btn btn-sm btn-ghost-secondary" on:click=toggle>
                                                        {if enabled { "disable" } else { "enable" }}
                                                    </button>
                                                    <button class="btn btn-sm btn-outline-danger ms-1" on:click=del>"delete"</button>
                                                </td>
                                            </tr>
                                        }
                                    }
                                />
                            })
                        }}
                    </tbody>
                </table>
            </div>
            <div class="card-body">
                <div class="row g-2">
                    <div class="col-md-5 mb-2">
                        <label class="form-label">"name"</label>
                        <input class="form-control" node_ref=sname placeholder="nightly"/>
                    </div>
                    <div class="col-md-4 mb-2">
                        <label class="form-label">"cron spec"</label>
                        <input class="form-control" node_ref=sspec placeholder="30 2 * * *"/>
                    </div>
                </div>
                <label class="form-label mt-2">"sync options (same JSON body as the form above)"</label>
                <textarea
                    class="form-control mono"
                    node_ref=sopts
                    placeholder="{\"host1\":\"imap.gmail.com\",\"gmail1\":true,\"user1\":\"...\",\"password1\":\"...\"}"
                ></textarea>
                <div class="d-flex align-items-center gap-3 mt-3">
                    <button class="btn btn-primary" on:click=add>"Add schedule"</button>
                    <span class=move || if bad.get() { "text-danger" } else { "text-muted" }>{move || msg.get()}</span>
                </div>
            </div>
        </div>
    }
}

#[component]
fn RunsSection() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    let log_el = NodeRef::<Pre>::new();

    {
        spawn_local(refresh_runs(a));
        // 15 s run-table refresh + 2 s transcript poll while a log is open
        let a2 = a;
        let iv = gloo_timers::callback::Interval::new(15_000, move || {
            spawn_local(refresh_runs(a2));
        });
        let a3 = a;
        let iv2 = gloo_timers::callback::Interval::new(2_000, move || {
            if a3.log_open.get_untracked().is_none() {
                return;
            }
            let a4 = a3;
            let el = log_el;
            spawn_local(async move {
                if let Some(id) = a4.log_open.get_untracked() {
                    if let Ok(t) = api_text("GET", &format!("/api/runs/{id}/log"), None).await {
                        a4.log_text.set(t);
                        el.with_untracked(|p| {
                            if let Some(p) = p {
                                p.set_scroll_top(p.scroll_height());
                            }
                        });
                    }
                }
            });
        });
        std::mem::forget((iv, iv2)); // keep the intervals alive for the page lifetime
    }

    let refresh = move |_| spawn_local(refresh_runs(a));

    view! {
        <div class="card mb-3">
            <div class="card-header">
                <h2 class="card-title">"Runs"</h2>
                <div class="card-actions ms-auto">
                    <button class="btn btn-sm btn-ghost-secondary" on:click=refresh>"refresh"</button>
                </div>
            </div>
            <div class="table-responsive">
                <table class="table card-table table-vcenter">
                    <thead><tr><th>"id"</th><th>"source"</th><th>"dry"</th><th>"state"</th><th>"exit"</th><th>"started"</th><th></th></tr></thead>
                    <tbody>
                        {move || if a.runs.get().is_empty() {
                            Either::Left(view! {
                                <tr><td colspan="7" class="text-muted">"no runs yet - start one above"</td></tr>
                            })
                        } else {
                            Either::Right(view! {
                                <For
                                    each=move || { let mut r = a.runs.get(); r.reverse(); r }
                                    key=move |r| (r.id, r.state.clone(), r.exit)
                                    children=move |r| {
                                        let id = r.id;
                                        let a2 = a;
                                        let state = if r.state == "done" {
                                            format!("{} (exit {})", r.state, r.exit.unwrap_or(-1))
                                        } else {
                                            r.state.clone()
                                        };
                                        view! {
                                            <tr>
                                                <td>{r.id}</td>
                                                <td>{r.source.clone()}</td>
                                                <td>{if r.dry { "yes" } else { "no" }}</td>
                                                <td><span class=format!("badge {}", st_badge(&r))>{state}</span></td>
                                                <td>{r.exit.map(|e| e.to_string()).unwrap_or_default()}</td>
                                                <td>{fmt_ts(r.started as i64)}</td>
                                                <td class="text-end">
                                                    <button class="btn btn-sm btn-ghost-primary" on:click=move |_| { a2.log_open.set(Some(id)); a2.log_text.set(String::new()); }>"log"</button>
                                                </td>
                                            </tr>
                                        }
                                    }
                                />
                            })
                        }}
                    </tbody>
                </table>
            </div>
            {move || a.log_open.get().map(|id| view! {
                <div class="card-body">
                    <pre class="log" node_ref=log_el>{a.log_text.get()}</pre>
                    <div class="text-muted mt-2">
                        {format!("transcript of run {id} (auto-refresh, passwords redacted)")}
                        <button class="btn btn-sm btn-ghost-secondary ms-2" on:click=move |_| a.log_open.set(None)>"close"</button>
                    </div>
                </div>
            })}
        </div>
    }
}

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

fn st_cls(r: &Run) -> &'static str {
    if r.state != "done" {
        "st-run"
    } else if r.exit == Some(0) {
        "st-done0"
    } else {
        "st-doneX"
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
        <Header/>
        <Show
            when=move || api.authed.get()
            fallback=move || view! { <LoginView/> }
        >
            <main>
                <SyncSection/>
                <SchedSection/>
                <RunsSection/>
            </main>
        </Show>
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
        <main class="login">
            <section>
                <h2>"sign in"</h2>
                {move || if a.classic_on.get() {
                        Either::Left(view! {
                            <div class="grid">
                                <input node_ref=u placeholder="username" prop:autocomplete="username"/>
                                <input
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
                                <button on:click=move |_| do_login(a, &u, &p, msg)>"login"</button>
                            </div>
                        })
                    } else {
                        Either::Right(view! { <div/> })
                    }}
                {move || if a.oidc_on.get() {
                    Either::Left(view! {
                        <p><a href="/api/oidc/start">"sign in with the identity provider"</a></p>
                    })
                } else {
                    Either::Right(view! { <div/> })
                }}
                // neither form available: almost always a plain --serve without
                // login flags (or a token-only server the browser can't use), so
                // say so instead of leaving an empty card
                {move || if !a.classic_on.get() && !a.oidc_on.get() {
                    Either::Left(view! {
                        <p class="msg">
                            "No UI login is configured on this server. Start it with "
                            <code>"--authuser <u> --authpassfile <f>"</code>
                            " or the OIDC flags. A bearer token ("
                            <code>"--apitoken"</code>
                            ") authenticates scripts only - a browser cannot send it."
                        </p>
                    })
                } else {
                    Either::Right(view! { <div/> })
                }}
                <p class="msg">{move || msg.get()}</p>
            </section>
        </main>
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
        <header>
            <h1>"iSMAIL"</h1>
            <span class="ver">{move || ver.get()}</span>
            <span class="tok">
                {move || if a.authed.get() {
                    Either::Left(view! {
                        <span class="who">{move || if a.open_on.get() { "open - no login".to_string() } else { a.me.get() }}</span>
                        {move || if a.open_on.get() {
                            Either::Right(view! { <span/> })
                        } else {
                            Either::Left(view! {
                                <button on:click=do_logout>"logout"</button>
                            })
                        }}
                    })
                } else {
                    Either::Right(view! { <span/> })
                }}
            </span>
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
        <section>
            <h2>"Ad-hoc sync"</h2>
            <div class="cols">
                <div>
                    <div class="grid">
                        <div><label>"host1"</label><input node_ref=h1/></div>
                        <div><label>"port1"</label><input node_ref=p1 placeholder="993"/></div>
                        <div><label>"user1"</label><input node_ref=u1/></div>
                        <div><label>"password1"</label><input node_ref=w1 type="password"/></div>
                    </div>
                    <div class="chk">
                        <input type="checkbox" checked=move || ssl1.get() on:change=move |ev| ssl1.set(event_target_checked(&ev))/>
                        <span>"ssl1"</span>
                        <input type="checkbox" on:change=move |ev| gmail1.set(event_target_checked(&ev))/>
                        <span>"gmail1"</span>
                    </div>
                </div>
                <div>
                    <div class="grid">
                        <div><label>"host2"</label><input node_ref=h2/></div>
                        <div><label>"port2"</label><input node_ref=p2 placeholder="993"/></div>
                        <div><label>"user2"</label><input node_ref=u2/></div>
                        <div><label>"password2"</label><input node_ref=w2 type="password"/></div>
                    </div>
                    <div class="chk">
                        <input type="checkbox" checked=move || ssl2.get() on:change=move |ev| ssl2.set(event_target_checked(&ev))/>
                        <span>"ssl2"</span>
                        <input type="checkbox" on:change=move |ev| gmail2.set(event_target_checked(&ev))/>
                        <span>"gmail2"</span>
                    </div>
                </div>
            </div>
            <div class="chk">
                <input type="checkbox" checked=move || dry.get() on:change=move |ev| dry.set(event_target_checked(&ev))/>
                <span>"dry"</span>
                <input type="checkbox" checked=move || sid.get() on:change=move |ev| sid.set(event_target_checked(&ev))/>
                <span>"syncinternaldates"</span>
                <input type="checkbox" checked=move || nfs.get() on:change=move |ev| nfs.set(event_target_checked(&ev))/>
                <span>"nofoldersizes"</span>
                <input type="checkbox" on:change=move |ev| del1.set(event_target_checked(&ev))/>
                <span>"delete1 (dangerous)"</span>
            </div>
            <label>
                "extra options (raw JSON, merged over the form - any CLI flag, e.g. "
                <code>"{\"exclude\":[\"m{Werbung}\"]}"</code>
                ")"
            </label>
            <textarea node_ref=extra placeholder="{}"></textarea>
            <p>
                <button class="pri" on:click=start>"Start run"</button>
                <span class=move || if bad.get() { "msg bad" } else { "msg" }>{move || msg.get()}</span>
            </p>
        </section>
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
        <section>
            <h2>
                "Schedules "
                <span style="text-transform:none">
                    "(cron: min hour dom mon dow, local time - evaluated in-process, no host crons)"
                </span>
            </h2>
            <table>
                <thead><tr><th>"id"</th><th>"name"</th><th>"spec"</th><th>"enabled"</th><th>"last fire"</th><th></th></tr></thead>
                <tbody>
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
                                    <td>{if enabled { "yes" } else { "no" }}</td>
                                    <td>{if s.last_fire > 0 { fmt_ts(s.last_fire * 60) } else { "-".into() }}</td>
                                    <td>
                                        <button on:click=toggle>{if enabled { "disable" } else { "enable" }}</button>
                                        " "
                                        <button class="danger" on:click=del>"delete"</button>
                                    </td>
                                </tr>
                            }
                        }
                    />
                </tbody>
            </table>
            <div class="grid" style="margin-top:14px">
                <div><label>"name"</label><input node_ref=sname placeholder="nightly"/></div>
                <div><label>"cron spec"</label><input node_ref=sspec placeholder="30 2 * * *"/></div>
            </div>
            <label>"sync options (same JSON body as the form above)"</label>
            <textarea
                node_ref=sopts
                placeholder="{\"host1\":\"imap.gmail.com\",\"gmail1\":true,\"user1\":\"...\",\"password1\":\"...\"}"
            ></textarea>
            <p>
                <button on:click=add>"Add schedule"</button>
                <span class=move || if bad.get() { "msg bad" } else { "msg" }>{move || msg.get()}</span>
            </p>
        </section>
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
        <section>
            <h2>"Runs "
                <button style="float:right" on:click=refresh>"refresh"</button>
            </h2>
            <table>
                <thead><tr><th>"id"</th><th>"source"</th><th>"dry"</th><th>"state"</th><th>"exit"</th><th>"started"</th><th></th></tr></thead>
                <tbody>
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
                                    <td class=st_cls(&r)>{state}</td>
                                    <td>{r.exit.map(|e| e.to_string()).unwrap_or_default()}</td>
                                    <td>{fmt_ts(r.started as i64)}</td>
                                    <td><button on:click=move |_| { a2.log_open.set(Some(id)); a2.log_text.set(String::new()); }>"log"</button></td>
                                </tr>
                            }
                        }
                    />
                </tbody>
            </table>
            {move || a.log_open.get().map(|id| view! {
                <pre node_ref=log_el>{a.log_text.get()}</pre>
                <p class="msg">
                    {format!("transcript of run {id} (auto-refresh, passwords redacted)")}
                    <button style="margin-left:10px" on:click=move |_| a.log_open.set(None)>"close"</button>
                </p>
            })}
        </section>
    }
}

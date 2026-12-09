//! Shared client state: the API types, the page router, and the fetch
//! plumbing every page uses. Mirrors the JSON shapes of src/api.rs.

use gloo_net::http::Request;
use leptos::html::Input;
use leptos::prelude::*;
use serde::Deserialize;
use serde_json::Value;
use wasm_bindgen::JsValue;

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Run {
    pub id: u64,
    pub dry: bool,
    pub state: String,
    #[serde(default)]
    pub exit: Option<i32>,
    pub started: u64,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Sched {
    pub id: u64,
    pub name: String,
    pub spec: String,
    /// the sync options JSON (same body as POST /api/sync) - the edit form
    /// prefills from it; older servers may omit it
    #[serde(default)]
    pub options: serde_json::Value,
    pub enabled: bool,
    pub last_fire: i64,
}

/// Hash-router pages: #/ (overview), #/sync, #/runs, #/schedules, #/logs,
/// #/settings. Hand-rolled because a full router crate is not worth a
/// dependency for six static routes in a wasm bundle.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Sync,
    Runs,
    Schedules,
    Logs,
    Settings,
}

/// Runs-page filter, carried in the hash (`#/runs/ok`, `#/runs/bad`, ...) so
/// overview tiles can deep-link a filtered view.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RunFilter {
    All,
    Running,
    Ok,
    Failed,
}

pub fn filter_slug(f: RunFilter) -> &'static str {
    match f {
        RunFilter::All => "",
        RunFilter::Running => "running",
        RunFilter::Ok => "ok",
        RunFilter::Failed => "bad",
    }
}

pub fn filter_from_slug(s: &str) -> RunFilter {
    match s {
        "running" => RunFilter::Running,
        "ok" => RunFilter::Ok,
        "bad" => RunFilter::Failed,
        _ => RunFilter::All,
    }
}

/// hash -> (page, runs filter). `#/runs`, `#/runs/ok`, `#/runs/bad`, ...
pub fn page_from_hash(h: &str) -> (Page, RunFilter) {
    let mut segs = h
        .trim_start_matches('#')
        .trim_start_matches('/')
        .trim_end_matches('/')
        .split('/');
    let first = segs.next().unwrap_or("");
    let second = segs.next().unwrap_or("");
    let p = match first {
        "sync" => Page::Sync,
        "runs" => Page::Runs,
        "schedules" => Page::Schedules,
        "logs" => Page::Logs,
        "settings" => Page::Settings,
        _ => Page::Overview,
    };
    (p, filter_from_slug(second))
}

pub fn page_title(p: Page) -> &'static str {
    match p {
        Page::Overview => "Overview",
        Page::Sync => "Ad-hoc sync",
        Page::Runs => "Runs",
        Page::Schedules => "Schedules",
        Page::Logs => "Server log",
        Page::Settings => "Settings",
    }
}

/// Shared state, provided by App to every component.
#[derive(Clone, Copy)]
pub struct Api {
    pub authed: RwSignal<bool>,
    pub me: RwSignal<String>,
    pub classic_on: RwSignal<bool>,
    pub oidc_on: RwSignal<bool>,
    /// no login and no API token configured: the server is open, so the UI
    /// must not offer a logout that would just strand the user on the login view
    pub open_on: RwSignal<bool>,
    pub runs: RwSignal<Vec<Run>>,
    pub schedules: RwSignal<Vec<Sched>>,
    pub log_open: RwSignal<Option<u64>>,
    pub log_text: RwSignal<String>,
    /// server event log (Logs page) - polled by App while page == Logs
    pub logs: RwSignal<Vec<String>>,
    pub logs_err: RwSignal<String>,
    pub page: RwSignal<Page>,
    /// runs-page filter (hash-driven; overview tiles deep-link it)
    pub run_filter: RwSignal<RunFilter>,
    /// mobile sidebar drawer (no Bootstrap JS is loaded - Leptos toggles it)
    pub nav_open: RwSignal<bool>,
    pub theme: RwSignal<String>,
}

// ---------- helpers ----------

/// fetch helper: same-origin cookies (the session) ride along automatically;
/// no Authorization header is sent.
pub async fn api_text(method: &str, path: &str, body: Option<Value>) -> Result<String, String> {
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

pub async fn api_json<T: serde::de::DeserializeOwned>(
    method: &str,
    path: &str,
    body: Option<Value>,
) -> Result<T, String> {
    let t = api_text(method, path, body).await?;
    serde_json::from_str(&t).map_err(|e| format!("bad JSON from {path}: {e}"))
}

pub async fn refresh_runs(a: Api) {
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

pub async fn refresh_schedules(a: Api) {
    match api_json::<Vec<Sched>>("GET", "/api/schedules", None).await {
        Ok(s) => a.schedules.set(s),
        Err(e) => {
            if e == "not logged in" {
                a.authed.set(false);
            }
        }
    }
}

pub fn val(r: &NodeRef<Input>) -> String {
    r.get()
        .map(|e| e.value().trim().to_string())
        .unwrap_or_default()
}

/// "YYYY-MM-DD HH:MM:SS" in the browser's local time - the format the
/// schedules/runs tables show (the raw Date::to_string is noise there)
pub fn fmt_dt(secs: i64) -> String {
    let d = js_sys::Date::new(&JsValue::from_f64(secs as f64 * 1000.0));
    let p = |n: f64| format!("{:02}", n as i32);
    format!(
        "{}-{}-{} {}:{}:{}",
        d.get_full_year() as i32,
        p(d.get_month() as f64 + 1.0),
        p(d.get_date() as f64),
        p(d.get_hours() as f64),
        p(d.get_minutes() as f64),
        p(d.get_seconds() as f64)
    )
}

pub fn fmt_uptime(secs: u64) -> String {
    let (d, rem) = (secs / 86_400, secs % 86_400);
    let (h, rem) = (rem / 3_600, rem % 3_600);
    let m = rem / 60;
    let mut parts: Vec<String> = Vec::new();
    if d > 0 {
        parts.push(format!("{d}d"));
    }
    if d > 0 || h > 0 {
        parts.push(format!("{h}h"));
    }
    parts.push(format!("{m}m"));
    parts.join(" ")
}

/// Status-pill class for a run's state (loader CSS: .pill + one of these).
pub fn st_pill(r: &Run) -> &'static str {
    if r.state != "done" {
        "st-run"
    } else if r.exit == Some(0) {
        "st-done0"
    } else {
        "st-doneX"
    }
}

// ---------- theme (data-theme, persisted in localStorage) ----------
// Modes: "auto" (default - light/dark follow the system), "dark", "light".
// The night-trawl CSS keys off html[data-theme]; "auto" is resolved to the
// effective mode via matchMedia - the loader.html pre-boot script does the
// same before wasm comes up, and re-applies on system switches while on auto.

pub fn saved_theme() -> String {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|ls| ls.get_item("ismail-theme").ok().flatten())
        .unwrap_or_else(|| "auto".into())
}

/// what the data-theme attribute actually holds for a saved mode
pub fn effective_theme(t: &str) -> String {
    if t == "auto" {
        let dark = web_sys::window()
            .and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok().flatten())
            .map(|mq| mq.matches())
            .unwrap_or(false);
        (if dark { "dark" } else { "light" }).into()
    } else {
        t.to_string()
    }
}

/// the topbar/settings toggle cycles auto -> dark -> light -> auto
pub fn next_theme(t: &str) -> &'static str {
    match t {
        "auto" => "dark",
        "dark" => "light",
        _ => "auto",
    }
}

pub fn apply_theme(t: &str) {
    if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
        if let Some(root) = doc.document_element() {
            let _ = root.set_attribute("data-theme", &effective_theme(t));
        }
    }
    if let Some(ls) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = ls.set_item("ismail-theme", t);
    }
}

/// navigate programmatically (keeps the hash in sync so back/forward works)
pub fn goto(a: Api, p: Page) {
    goto_filter(a, p, RunFilter::All);
}

/// goto with a runs filter: the hash carries it (`#/runs/ok`) so the router,
/// back/forward and deep links all agree
pub fn goto_filter(a: Api, p: Page, f: RunFilter) {
    a.page.set(p);
    if p == Page::Runs {
        a.run_filter.set(f);
    }
    a.nav_open.set(false);
    let base = match p {
        Page::Overview => "",
        Page::Sync => "/sync",
        Page::Runs => "/runs",
        Page::Schedules => "/schedules",
        Page::Logs => "/logs",
        Page::Settings => "/settings",
    };
    let slug = match (p, f) {
        (Page::Runs, RunFilter::All) => base.to_string(),
        (Page::Runs, _) => format!("{}/{}", base, filter_slug(f)),
        _ => base.to_string(),
    };
    if let Some(w) = web_sys::window() {
        let _ = w.location().set_hash(&slug);
    }
}

/// friendly label for a schedule spec (mirrors the backend Spec::label so the
/// table never shows cron jargon for friendly specs)
pub fn spec_label(spec: &str) -> String {
    if spec == "push" {
        return "push (IDLE)".into();
    }
    if let Some(n) = spec.strip_suffix('m') {
        return format!("every {n} minutes");
    }
    if let Some(n) = spec.strip_suffix('h') {
        return format!("every {n} hour(s)");
    }
    if let Some(rest) = spec.strip_prefix("daily") {
        return format!("daily {}", rest.trim_start_matches('@'));
    }
    if let Some(rest) = spec.strip_prefix("weekly") {
        let rest = rest.trim_start_matches(':');
        return match rest.split_once('@') {
            Some((d, t)) => format!("weekly {d} {t}"),
            None => format!("weekly {rest}"),
        };
    }
    format!("cron {spec}")
}

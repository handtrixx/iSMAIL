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

pub fn page_from_hash(h: &str) -> Page {
    match h
        .trim_start_matches('#')
        .trim_start_matches('/')
        .trim_end_matches('/')
    {
        "sync" => Page::Sync,
        "runs" => Page::Runs,
        "schedules" => Page::Schedules,
        "logs" => Page::Logs,
        "settings" => Page::Settings,
        _ => Page::Overview,
    }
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

pub fn fmt_ts(secs: i64) -> String {
    js_sys::Date::new(&JsValue::from_f64(secs as f64 * 1000.0))
        .to_string()
        .into()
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

/// Tabler badge background for a run's state.
pub fn st_badge(r: &Run) -> &'static str {
    if r.state != "done" {
        "bg-yellow-lt"
    } else if r.exit == Some(0) {
        "bg-success-lt"
    } else {
        "bg-danger-lt"
    }
}

// ---------- theme (Tabler data-bs-theme, persisted in localStorage) ----------
// Modes: "auto" (default - light/dark follow the system), "dark", "light".
// The vendored Tabler 1.8.1 core CSS only reacts to an explicit light/dark
// (it has no prefers-color-scheme block), so "auto" is resolved to the
// effective mode via matchMedia - the loader.html pre-boot script does the
// same before wasm comes up, and re-applies on system switches while on auto.

pub fn saved_theme() -> String {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|ls| ls.get_item("ismail-theme").ok().flatten())
        .unwrap_or_else(|| "auto".into())
}

/// what the data-bs-theme attribute actually holds for a saved mode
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
            let _ = root.set_attribute("data-bs-theme", &effective_theme(t));
        }
    }
    if let Some(ls) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = ls.set_item("ismail-theme", t);
    }
}

/// navigate programmatically (keeps the hash in sync so back/forward works)
pub fn goto(a: Api, p: Page) {
    a.page.set(p);
    a.nav_open.set(false);
    let slug = match p {
        Page::Overview => "",
        Page::Sync => "/sync",
        Page::Runs => "/runs",
        Page::Schedules => "/schedules",
        Page::Logs => "/logs",
        Page::Settings => "/settings",
    };
    if let Some(w) = web_sys::window() {
        let _ = w.location().set_hash(slug);
    }
}

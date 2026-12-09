//! iSMAIL operations UI - Leptos CSR, compiled to web assembly and embedded
//! into the ismail binary. There is no JavaScript source: the whole front end
//! is Rust. It speaks the same JSON API the CLI contract is mirrored on
//! (src/api.rs): version, ad-hoc sync, runs + live transcripts, schedules,
//! the server event log and read-only server info.
//!
//! Auth model (v0.7): the static assets (loader/app.js/app.wasm) and
//! /api/whoami + /api/login are public; everything else under /api/ needs a
//! login session cookie (classic username/password or OIDC - both configured
//! server-side) or the API bearer token. The app asks /api/whoami on load and
//! shows the login view when the session is missing or expired. With neither a
//! login nor a token configured the server is open: whoami reports open:true
//! and the app renders straight away.
//!
//! Layout (v0.9, restyled v0.10): a real dashboard - an instrument rail with
//! hash-based page routing (#/, #/sync, #/runs, #/schedules, #/logs,
//! #/settings). No framework JS is loaded; the mobile drawer and every
//! interaction are Leptos. Styling is the bespoke night-trawl design system
//! in static/loader.html (CSS + embedded IBM Plex Mono, no vendored
//! stylesheet), dark or light via data-theme (user toggle, persisted).

mod icons;
mod layout;
mod login;
mod pages;
mod state;

use leptos::either::Either;
use leptos::mount::mount_to_body;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;
use state::*;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(start)]
pub fn main() {
    mount_to_body(App);
}

/// stick an element to the bottom (live tails) - queried by id so the poll
/// does not need the page component's NodeRef
fn scroll_bottom(sel: &str) {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector(sel).ok().flatten())
        .inspect(|el| el.set_scroll_top(el.scroll_height()));
}

#[component]
pub fn App() -> impl IntoView {
    let (initial_page, initial_filter) = web_sys::window()
        .map(|w| w.location().hash().unwrap_or_default())
        .map(|h| page_from_hash(&h))
        .unwrap_or((Page::Overview, RunFilter::All));
    let theme = saved_theme();
    apply_theme(&theme);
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
        logs: RwSignal::new(vec![]),
        logs_err: RwSignal::new(String::new()),
        page: RwSignal::new(initial_page),
        run_filter: RwSignal::new(initial_filter),
        nav_open: RwSignal::new(false),
        theme: RwSignal::new(theme),
    };
    provide_context(api);
    {
        // hash router: react to back/forward and manual hash edits
        let a = api;
        let closure = Closure::wrap(Box::new(move || {
            if let Some(w) = web_sys::window() {
                if let Ok(h) = w.location().hash() {
                    let (p, f) = page_from_hash(&h);
                    a.page.set(p);
                    a.run_filter.set(f);
                }
            }
        }) as Box<dyn FnMut()>);
        if let Some(w) = web_sys::window() {
            let _ =
                w.add_event_listener_with_callback("hashchange", closure.as_ref().unchecked_ref());
        }
        closure.forget();
    }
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
    {
        // global polling while authenticated: the stat cards, the sidebar
        // "running" badge and every table ride on these signals. Intervals
        // are deliberately leaked (leptos on_cleanup requires Send closures,
        // gloo timers are not Send); each one is a cheap signal-guarded no-op
        // outside its page - the same pattern v0.8 used.
        Effect::new(move |_| {
            if !api.authed.get() {
                return; // unauthenticated: the API would only 401
            }
            let a = api;
            spawn_local(async move {
                refresh_runs(a).await;
                refresh_schedules(a).await;
            });
            let a2 = api;
            let iv = gloo_timers::callback::Interval::new(15_000, move || {
                let a3 = a2;
                spawn_local(async move {
                    refresh_runs(a3).await;
                    refresh_schedules(a3).await;
                });
            });
            // transcript poll (2 s) only while a run log is open on the Runs page
            let a4 = api;
            let iv2 = gloo_timers::callback::Interval::new(2_000, move || {
                if a4.page.get_untracked() != Page::Runs || a4.log_open.get_untracked().is_none() {
                    return;
                }
                let a5 = a4;
                spawn_local(async move {
                    if let Some(id) = a5.log_open.get_untracked() {
                        if let Ok(t) = api_text("GET", &format!("/api/runs/{id}/log"), None).await {
                            a5.log_text.set(t);
                            scroll_bottom("#run-transcript");
                        }
                    }
                });
            });
            // event log poll (5 s) only while the Logs page is showing
            let a6 = api;
            let iv3 = gloo_timers::callback::Interval::new(5_000, move || {
                if a6.page.get_untracked() != Page::Logs {
                    return;
                }
                let a7 = a6;
                spawn_local(async move {
                    match api_json::<Vec<String>>("GET", "/api/logs", None).await {
                        Ok(v) => {
                            a7.logs.set(v);
                            a7.logs_err.set(String::new());
                            scroll_bottom("#event-log");
                        }
                        Err(e) => a7.logs_err.set(e),
                    }
                });
            });
            std::mem::forget((iv, iv2, iv3));
        });
    }
    view! {
        {move || if api.authed.get() {
            Either::Left(view! { <layout::Shell/> })
        } else {
            Either::Right(view! { <login::LoginView/> })
        }}
    }
}

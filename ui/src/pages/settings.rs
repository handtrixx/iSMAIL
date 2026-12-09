//! Settings: the knobs that are safe to change at runtime (run history and
//! event log caps, stored server-side in settings.json) plus appearance.
//! Server info and auth modes stay read-only - auth is flag-driven at startup
//! on purpose, and the page says so. Secrets never travel to the browser.

use crate::state::*;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

fn sv(c: Option<&Value>, key: &str) -> String {
    match c.and_then(|c| c.get(key)) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => "-".into(),
    }
}

fn auth_bool(c: Option<&Value>, key: &str) -> bool {
    c.and_then(|c| c.get("auth"))
        .and_then(|a| a.get(key))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

#[component]
pub fn SettingsPage() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    let cfg = RwSignal::new(Option::<Value>::None);
    {
        let c2 = cfg;
        spawn_local(async move {
            if let Ok(v) = api_json::<Value>("GET", "/api/config", None).await {
                c2.set(Some(v));
            }
        });
    }
    let refresh = move |_| {
        let c3 = cfg;
        spawn_local(async move {
            if let Ok(v) = api_json::<Value>("GET", "/api/config", None).await {
                c3.set(Some(v));
            }
        });
    };
    let toggle_theme = move |_| {
        let next = next_theme(&a.theme.get());
        a.theme.set(next.to_string());
        apply_theme(next);
    };
    let mode = |c: Option<&Value>, key: &str| {
        if auth_bool(c, key) {
            "pill st-on"
        } else {
            "pill st-off"
        }
    };
    let mode_txt = |c: Option<&Value>, key: &str| {
        if auth_bool(c, key) {
            "enabled"
        } else {
            "off"
        }
    };
    // server limits (settings.json) - the only runtime-writable server config
    let (rk, lk) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let (lmsg, lbad) = (RwSignal::new(String::new()), RwSignal::new(false));
    {
        spawn_local(async move {
            if let Ok(v) = api_json::<Value>("GET", "/api/settings", None).await {
                rk.set(
                    v.get("runs_keep")
                        .and_then(Value::as_u64)
                        .map(|n| n.to_string())
                        .unwrap_or_default(),
                );
                lk.set(
                    v.get("log_keep")
                        .and_then(Value::as_u64)
                        .map(|n| n.to_string())
                        .unwrap_or_default(),
                );
            }
        });
    }
    let save_limits = move |_| {
        lmsg.set(String::new());
        lbad.set(false);
        let (Ok(rn), Ok(ln)) = (rk.get().parse::<u64>(), lk.get().parse::<u64>()) else {
            lmsg.set("both fields must be numbers".into());
            lbad.set(true);
            return;
        };
        spawn_local(async move {
            match api_text(
                "PUT",
                "/api/settings",
                Some(json!({"runs_keep": rn, "log_keep": ln})),
            )
            .await
            {
                Ok(_) => {
                    lmsg.set("saved - applied live".into());
                    refresh_schedules(a).await; // cheap: proves the session works
                }
                Err(e) => {
                    lmsg.set(e);
                    lbad.set(true);
                }
            }
        });
    };
    view! {
        <div class="cols2">
            <div>
                <div class="panel">
                    <header>
                        <div class="t">
                            <h3>"Server limits"</h3>
                            <div class="sub">"stored in settings.json, applied without a restart"</div>
                        </div>
                    </header>
                    <div class="body">
                        <div class="pair">
                            <div class="field">
                                <label>"runs kept in memory"</label>
                                <input value=move || rk.get() on:input=move |ev| rk.set(event_target_value(&ev))/>
                            </div>
                            <div class="field">
                                <label>"server log events kept"</label>
                                <input value=move || lk.get() on:input=move |ev| lk.set(event_target_value(&ev))/>
                            </div>
                        </div>
                        <div class="row mt">
                            <button class="pri" on:click=save_limits>"Save limits"</button>
                            <span class=move || if lbad.get() { "msg bad" } else { "msg" }>{move || lmsg.get()}</span>
                        </div>
                    </div>
                </div>
                <div class="panel" style="margin-top:20px">
                    <header>
                        <div class="t"><h3>"About this server"</h3></div>
                        <div class="acts"><button class="small" on:click=refresh>"refresh"</button></div>
                    </header>
                    <div class="tbl">
                        <table>
                            <tbody>
                                {move || cfg.get().map(|c| {
                                    let up = c
                                        .get("uptime")
                                        .and_then(Value::as_u64)
                                        .unwrap_or(0);
                                    view! {
                                        <tr><td class="dim">"version"</td><td>{sv(Some(&c), "version")}</td></tr>
                                        <tr><td class="dim">"CLI contract options"</td><td>{sv(Some(&c), "contract")}</td></tr>
                                        <tr><td class="dim">"listening on"</td><td><code>{sv(Some(&c), "listen")}</code></td></tr>
                                        <tr><td class="dim">"schedule file"</td><td><code>{sv(Some(&c), "sched_file")}</code></td></tr>
                                        <tr><td class="dim">"runs kept in memory"</td><td>{sv(Some(&c), "runs")}</td></tr>
                                        <tr><td class="dim">"uptime"</td><td>{fmt_uptime(up)}</td></tr>
                                    }
                                })}
                            </tbody>
                        </table>
                    </div>
                </div>
            </div>
            <div>
                <div class="panel">
                    <header>
                        <div class="t">
                            <h3>"Authentication"</h3>
                            <div class="sub">"modes only - secrets never leave the server"</div>
                        </div>
                    </header>
                    <div class="body">
                        {move || cfg.get().map(|c| {
                            view! {
                                <div class="fields">
                                    <div class="row">
                                        <span class="dim">"UI login (classic):"</span>
                                        <span class=mode(Some(&c), "classic")>{mode_txt(Some(&c), "classic")}</span>
                                    </div>
                                    <div class="row">
                                        <span class="dim">"UI login (OIDC):"</span>
                                        <span class=mode(Some(&c), "oidc")>{mode_txt(Some(&c), "oidc")}</span>
                                    </div>
                                    <div class="row">
                                        <span class="dim">"API bearer token:"</span>
                                        <span class=mode(Some(&c), "token")>{mode_txt(Some(&c), "token")}</span>
                                    </div>
                                    {if auth_bool(Some(&c), "open") {
                                        leptos::either::Either::Left(view! {
                                            <div class="notice warn">
                                                "This server has no login and no API token: anyone who can reach "
                                                <code>{sv(Some(&c), "listen")}</code>
                                                " can start syncs. Bind to loopback, or set --authuser/--authpassfile and --apitoken."
                                            </div>
                                        })
                                    } else {
                                        leptos::either::Either::Right(view! { <div/> })
                                    }}
                                    <div class="notice info">
                                        "Login mechanisms are configured with server flags at startup - changing them here would
                                         mean changing the security posture mid-session, so this page only reports them."
                                    </div>
                                </div>
                            }
                        })}
                    </div>
                </div>
                <div class="panel" style="margin-top:20px">
                    <header>
                        <div class="t"><h3>"Appearance"</h3></div>
                    </header>
                    <div class="body">
                        <div class="row">
                            <span class="dim">"theme (saved in this browser):"</span>
                            <span class="pill st-off">{move || {
                                let t = a.theme.get();
                                let e = effective_theme(&t);
                                if e == t {
                                    t
                                } else {
                                    format!("{t} ({e})")
                                }
                            }}</span>
                            <button class="small" on:click=toggle_theme>"switch theme"</button>
                        </div>
                    </div>
                </div>
            </div>
        </div>
    }
}

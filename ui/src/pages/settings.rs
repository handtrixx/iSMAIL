//! Settings: read-only server info from /api/config plus the appearance
//! toggle. Secrets never travel to the browser - this page shows modes and
//! paths, and says so.

use crate::state::*;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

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
    view! {
        <div class="cols2">
            <div class="panel">
                <header>
                    <div class="t"><h3>"Server"</h3></div>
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

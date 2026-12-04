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
    view! {
        <div class="row row-cards">
            <div class="col-lg-6">
                <div class="card">
                    <div class="card-header">
                        <h2 class="card-title">"Server"</h2>
                        <div class="card-actions ms-auto">
                            <button class="btn btn-sm btn-ghost-secondary" on:click=refresh>"refresh"</button>
                        </div>
                    </div>
                    <div class="table-responsive">
                        <table class="table card-table table-vcenter">
                            <tbody>
                                {move || cfg.get().map(|c| {
                                    let up = c
                                        .get("uptime")
                                        .and_then(Value::as_u64)
                                        .unwrap_or(0);
                                    view! {
                                        <tr><td class="text-muted">"version"</td><td>{sv(Some(&c), "version")}</td></tr>
                                        <tr><td class="text-muted">"CLI contract options"</td><td>{sv(Some(&c), "contract")}</td></tr>
                                        <tr><td class="text-muted">"listening on"</td><td><code>{sv(Some(&c), "listen")}</code></td></tr>
                                        <tr><td class="text-muted">"schedule file"</td><td><code>{sv(Some(&c), "sched_file")}</code></td></tr>
                                        <tr><td class="text-muted">"runs kept in memory"</td><td>{sv(Some(&c), "runs")}</td></tr>
                                        <tr><td class="text-muted">"uptime"</td><td>{fmt_uptime(up)}</td></tr>
                                    }
                                })}
                            </tbody>
                        </table>
                    </div>
                </div>
            </div>
            <div class="col-lg-6">
                <div class="card">
                    <div class="card-header">
                        <div>
                            <h2 class="card-title">"Authentication"</h2>
                            <div class="card-subtitle">"modes only - secrets never leave the server"</div>
                        </div>
                    </div>
                    <div class="card-body">
                        {move || cfg.get().map(|c| {
                            view! {
                                <div class="d-flex flex-column gap-2">
                                    <div>
                                        <span class="me-2 text-muted">"UI login (classic):"</span>
                                        <span class=format!("badge {}", if auth_bool(Some(&c), "classic") { "bg-success-lt" } else { "bg-secondary-lt" })>
                                            {if auth_bool(Some(&c), "classic") { "enabled" } else { "off" }}
                                        </span>
                                    </div>
                                    <div>
                                        <span class="me-2 text-muted">"UI login (OIDC):"</span>
                                        <span class=format!("badge {}", if auth_bool(Some(&c), "oidc") { "bg-success-lt" } else { "bg-secondary-lt" })>
                                            {if auth_bool(Some(&c), "oidc") { "enabled" } else { "off" }}
                                        </span>
                                    </div>
                                    <div>
                                        <span class="me-2 text-muted">"API bearer token:"</span>
                                        <span class=format!("badge {}", if auth_bool(Some(&c), "token") { "bg-success-lt" } else { "bg-secondary-lt" })>
                                            {if auth_bool(Some(&c), "token") { "enabled" } else { "off" }}
                                        </span>
                                    </div>
                                    {if auth_bool(Some(&c), "open") {
                                        leptos::either::Either::Left(view! {
                                            <div class="alert alert-warning mb-0 mt-2">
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
                <div class="card mt-3">
                    <div class="card-header">
                        <h2 class="card-title">"Appearance"</h2>
                    </div>
                    <div class="card-body d-flex align-items-center gap-3">
                        <span class="text-muted">"theme (saved in this browser):"</span>
                        <span class="badge bg-primary-lt">{move || {
                            let t = a.theme.get();
                            let e = effective_theme(&t);
                            if e == t {
                                t
                            } else {
                                format!("{t} ({e})")
                            }
                        }}</span>
                        <button class="btn btn-sm btn-ghost-secondary" on:click=toggle_theme>"switch theme"</button>
                    </div>
                </div>
            </div>
        </div>
    }
}

//! Dashboard shell: night-trawl instrument rail + top bar. The rail is a fixed
//!   sidebar on desktop and a slide-in drawer below lg (the loader ships that
//!   CSS - no framework JS anywhere in this project). The top bar carries the
//!   page title, the sonar trawling beacon and the color-mode cycle.

use crate::icons::{IconLogout, IconTheme, IconUser};
use crate::pages;
use crate::state::*;
use leptos::either::Either;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

/// the iSMAIL mark: Ishmael's ship trawling a mail-fish (geometry shared with
/// docs/ismail-logo.svg, bubbles dropped for legibility at 34 px)
#[component]
pub fn Mark() -> impl IntoView {
    view! {
        <svg viewBox="0 0 120 120" role="img" aria-label="iSMAIL">
            <circle cx="60" cy="60" r="57" fill="#0e1116" stroke="#2d333b" stroke-width="2"/>
            <line x1="58" y1="44" x2="58" y2="76" stroke="#e6edf3" stroke-width="3"/>
            <path d="M60 44 L74 60 L60 60 Z" fill="#58a6ff"/>
            <path d="M58 42 C 92 36, 108 66, 88 92" fill="none" stroke="#e6edf3" stroke-width="1.6" stroke-dasharray="3 2.4"/>
            <path d="M20 76 L92 76 L85 88 L30 88 Z" fill="#f78166"/>
            <rect x="38" y="70" width="14" height="6" fill="#f78166"/>
            <path d="M10 91 q 8 -5 16 0 t 16 0 t 16 0 t 16 0 t 16 0 t 16 0" fill="none" stroke="#58a6ff" stroke-width="2.6" stroke-linecap="round"/>
            <path d="M20 98 q 8 -4 16 0 t 16 0 t 16 0 t 16 0" fill="none" stroke="#58a6ff" stroke-width="2.2" stroke-linecap="round" opacity=".7"/>
            <g transform="rotate(-8 60 108)">
                <path d="M42 102 L33 97 L33 115 L42 113 Z" fill="#e6edf3"/>
                <rect x="42" y="98" width="34" height="21" rx="2" fill="#e6edf3"/>
                <path d="M43 101 L59 111.5 L75 101" fill="none" stroke="#30363d" stroke-width="2.2"/>
                <circle cx="71" cy="108" r="1.8" fill="#161b22"/>
            </g>
        </svg>
    }
}

#[component]
pub fn Shell() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    view! {
        <div class="shell">
            <Sidebar/>
            {move || if a.nav_open.get() {
                Either::Left(view! {
                    <div class="backdrop" on:click=move |_| a.nav_open.set(false)></div>
                })
            } else {
                Either::Right(view! { <div/> })
            }}
            <div class="wrap">
                <Topbar/>
                <main class="page">
                    <Show when=move || a.page.get() == Page::Overview>
                        <pages::overview::OverviewPage/>
                    </Show>
                    <Show when=move || a.page.get() == Page::Sync>
                        <pages::sync::SyncPage/>
                    </Show>
                    <Show when=move || a.page.get() == Page::Runs>
                        <pages::runs::RunsPage/>
                    </Show>
                    <Show when=move || a.page.get() == Page::Schedules>
                        <pages::schedules::SchedulesPage/>
                    </Show>
                    <Show when=move || a.page.get() == Page::Logs>
                        <pages::logs::LogsPage/>
                    </Show>
                    <Show when=move || a.page.get() == Page::Settings>
                        <pages::settings::SettingsPage/>
                    </Show>
                </main>
            </div>
        </div>
    }
}

#[component]
fn Sidebar() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    let ver = RwSignal::new(String::new());
    {
        // /api/version is authenticated - the shell only mounts when authed
        spawn_local(async move {
            if let Ok(v) = api_json::<Value>("GET", "/api/version", None).await {
                if let Some(vv) = v.get("version").and_then(Value::as_str) {
                    ver.set(format!("v{vv}"));
                }
            }
        });
    }
    let item = move |p: Page, href: &'static str, label: &'static str| {
        let a2 = a;
        view! {
            <a
                class="nav"
                class:active=move || a2.page.get() == p
                href=href
                on:click=move |_| a2.nav_open.set(false)
            >
                <span>{label}</span>
            </a>
        }
    };
    let running_count = move || a.runs.get().iter().filter(|r| r.state != "done").count();
    view! {
        <aside class="rail" class:app-open=move || a.nav_open.get()>
            <div class="brand">
                <Mark/>
                <span class="name">"iSMAIL"</span>
                <span class="ver">{move || ver.get()}</span>
            </div>
            {item(Page::Overview, "#/", "Overview")}
            {item(Page::Sync, "#/sync", "Ad-hoc sync")}
            <a
                class="nav"
                class:active=move || a.page.get() == Page::Runs
                href="#/runs"
                on:click=move |_| a.nav_open.set(false)
            >
                <span>"Runs"</span>
                {move || if running_count() > 0 {
                    Either::Left(view! { <span class="count">{running_count()}</span> })
                } else {
                    Either::Right(view! { <span/> })
                }}
            </a>
            {item(Page::Schedules, "#/schedules", "Schedules")}
            {item(Page::Logs, "#/logs", "Server log")}
            {item(Page::Settings, "#/settings", "Settings")}
        </aside>
    }
}

#[component]
fn Topbar() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    // the sonar beacon: lights while any run is out trawling (state != done)
    let trawling = move || a.runs.get().iter().any(|r| r.state != "done");
    let logout = move || {
        spawn_local(async move {
            let _ = api_text("POST", "/api/logout", None).await;
            a.authed.set(false);
            a.me.set(String::new());
            a.log_open.set(None);
        });
    };
    // the account/appearance popover: one user button, menu pops on click
    let menu_open = RwSignal::new(false);
    view! {
        <header class="top">
            <button
                class="hamb"
                aria-label="menu"
                on:click=move |_| a.nav_open.set(true)
            >"☰"</button>
            <h2>{move || page_title(a.page.get())}</h2>
            <div class="right">
                <span class=move || if trawling() { "beacon on" } else { "beacon" }>
                    <span class="dot"></span>
                    {move || if trawling() { "trawling" } else { "" }}
                </span>
                <button
                    class="userbtn"
                    aria-label="account and appearance"
                    aria-expanded=move || menu_open.get()
                    on:click=move |_| menu_open.update(|v| *v = !*v)
                >
                    <IconUser/>
                </button>
                {move || if menu_open.get() {
                    Either::Left(view! {
                        <div class="menu-catch" on:click=move |_| menu_open.set(false)></div>
                        <div class="menu" role="menu">
                            <button
                                class="menu-row"
                                role="menuitem"
                                title="cycle color mode: auto -> dark -> light"
                                on:click=move |_| {
                                    let next = next_theme(&a.theme.get());
                                    a.theme.set(next.to_string());
                                    apply_theme(next);
                                    menu_open.set(false);
                                }
                            >
                                <IconTheme/>
                                <span>{move || format!("theme: {}", a.theme.get())}</span>
                            </button>
                            {move || if a.open_on.get() {
                                Either::Left(view! {
                                    <div class="menu-row"><span class="dim">"open - no login"</span></div>
                                })
                            } else {
                                Either::Right(view! {
                                    <div class="menu-row">
                                        <span class="dim">"signed in"</span>
                                        <span>{move || a.me.get()}</span>
                                    </div>
                                })
                            }}
                            <button
                                class="menu-row danger"
                                role="menuitem"
                                on:click=move |_| {
                                    logout();
                                    menu_open.set(false);
                                }
                            >
                                <IconLogout/>
                                <span>"logout"</span>
                            </button>
                        </div>
                    })
                } else {
                    Either::Right(view! { <div/> })
                }}
            </div>
        </header>
    }
}

//! Dashboard shell: Tabler vertical sidebar + top bar. The sidebar is a
//! sibling of .page-wrapper inside .page (Tabler's navbar-expand-lg vertical
//! layout); on small screens a custom CSS drawer slides it in (the loader
//! ships that CSS - no Bootstrap JS anywhere in this project).

use crate::pages;
use crate::state::*;
use leptos::either::Either;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

#[component]
pub fn Shell() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    view! {
        <div class="page">
            <Sidebar/>
            {move || if a.nav_open.get() {
                Either::Left(view! {
                    <div class="app-backdrop" on:click=move |_| a.nav_open.set(false)></div>
                })
            } else {
                Either::Right(view! { <div/> })
            }}
            <div class="page-wrapper">
                <Topbar/>
                <div class="page-body">
                    <div class="container-xl">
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
                    </div>
                </div>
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
            <li class="nav-item" class:active=move || a2.page.get() == p>
                <a
                    class="nav-link"
                    href=href
                    on:click=move |_| a2.nav_open.set(false)
                >
                    <span class="nav-link-title">{label}</span>
                </a>
            </li>
        }
    };
    let running_badge = move || {
        let n = a.runs.get().iter().filter(|r| r.state != "done").count();
        if n == 0 {
            Either::Right(view! { <span/> })
        } else {
            Either::Left(view! { <span class="badge bg-yellow-lt ms-2">{n}</span> })
        }
    };
    view! {
        <aside class="navbar navbar-vertical navbar-expand-lg app-sidebar" class:app-open=move || a.nav_open.get()>
            <div class="container-fluid">
                <div class="d-flex align-items-center mb-2">
                    <h1 class="navbar-brand navbar-brand-autodark mb-0">
                        <a href="#/"><span class="h2 mb-0">"iSMAIL"</span></a>
                        <span class="badge bg-primary-lt ms-2 align-middle">{move || ver.get()}</span>
                    </h1>
                </div>
                <div class="navbar-collapse collapse" class:show=move || a.nav_open.get()>
                    <ul class="navbar-nav pt-lg-3">
                        {item(Page::Overview, "#/", "Overview")}
                        {item(Page::Sync, "#/sync", "Ad-hoc sync")}
                        <li class="nav-item" class:active=move || a.page.get() == Page::Runs>
                            <a
                                class="nav-link"
                                href="#/runs"
                                on:click=move |_| a.nav_open.set(false)
                            >
                                <span class="nav-link-title">"Runs"</span>
                                {running_badge}
                            </a>
                        </li>
                        {item(Page::Schedules, "#/schedules", "Schedules")}
                        {item(Page::Logs, "#/logs", "Server log")}
                        {item(Page::Settings, "#/settings", "Settings")}
                    </ul>
                </div>
            </div>
        </aside>
    }
}

#[component]
fn Topbar() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    let do_logout = move |_| {
        spawn_local(async move {
            let _ = api_text("POST", "/api/logout", None).await;
            a.authed.set(false);
            a.me.set(String::new());
            a.log_open.set(None);
        });
    };
    let toggle_theme = move |_| {
        let next = next_theme(&a.theme.get());
        a.theme.set(next.to_string());
        apply_theme(next);
    };
    view! {
        <header class="navbar navbar-expand-md d-print-none">
            <div class="container-xl">
                <button
                    class="btn btn-icon btn-ghost-secondary d-lg-none me-2"
                    aria-label="menu"
                    on:click=move |_| a.nav_open.set(true)
                >
                    <span class="d-inline-block">"☰"</span>
                </button>
                <div>
                    <div class="page-pretitle">"iSMAIL"</div>
                    <h2 class="page-title m-0">{move || page_title(a.page.get())}</h2>
                </div>
                <div class="navbar-nav flex-row order-md-last ms-auto align-items-center gap-2">
                    <button
                        class="btn btn-sm btn-ghost-secondary"
                        title="cycle color mode: auto -> dark -> light"
                        on:click=toggle_theme
                    >
                        {move || match a.theme.get().as_str() {
                            "dark" => "\u{1F319} dark",
                            "light" => "\u{2600} light",
                            _ => "\u{1F317} auto",
                        }}
                    </button>
                    {move || if a.open_on.get() {
                        Either::Left(view! { <span class="text-muted">"open - no login"</span> })
                    } else {
                        Either::Right(view! {
                            <span class="text-muted">{move || a.me.get()}</span>
                            <button class="btn btn-ghost-secondary btn-sm" on:click=do_logout>"logout"</button>
                        })
                    }}
                </div>
            </div>
        </header>
    }
}

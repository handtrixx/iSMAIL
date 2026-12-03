//! Server log: the in-memory event log from /api/logs (boot, run lifecycle,
//! schedule changes, logins). App polls it while this page is shown; the
//! button forces an immediate refresh.

use crate::state::*;
use leptos::either::Either;
use leptos::prelude::*;
use leptos::task::spawn_local;

#[component]
pub fn LogsPage() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    {
        // immediate first fetch on mount (the 5 s poll is global in App)
        let l2 = a.logs;
        let e2 = a.logs_err;
        spawn_local(async move {
            match api_json::<Vec<String>>("GET", "/api/logs", None).await {
                Ok(v) => l2.set(v),
                Err(e) => e2.set(e),
            }
        });
    }
    let refresh = move |_| {
        let l4 = a.logs;
        let e4 = a.logs_err;
        spawn_local(async move {
            match api_json::<Vec<String>>("GET", "/api/logs", None).await {
                Ok(v) => l4.set(v),
                Err(e) => e4.set(e),
            }
        });
    };
    view! {
        <div class="card mb-3">
            <div class="card-header">
                <div>
                    <h2 class="card-title">"Server log"</h2>
                    <div class="card-subtitle">
                        "last 300 events (kept in memory, newest last) - run transcripts live under Runs"
                    </div>
                </div>
                <div class="card-actions ms-auto">
                    <button class="btn btn-sm btn-ghost-secondary" on:click=refresh>"refresh"</button>
                </div>
            </div>
            <div class="card-body">
                {move || {
                    let e = a.logs_err.get();
                    if e.is_empty() {
                        Either::Right(view! { <div/> })
                    } else {
                        Either::Left(view! { <div class="text-danger mb-2">{e}</div> })
                    }
                }}
                <pre id="event-log" class="log">{move || a.logs.get().join("\n")}</pre>
            </div>
        </div>
    }
}

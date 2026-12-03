//! Runs: the full run table plus the live transcript of the selected run.
//! App's global poll refreshes the table (15 s) and streams the open
//! transcript (2 s); this component only renders and wires the buttons.

use crate::state::*;
use leptos::either::Either;
use leptos::prelude::*;

#[component]
pub fn RunsPage() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    let open = move |id: u64| {
        a.log_text.set(String::new());
        a.log_open.set(Some(id));
    };
    view! {
        <div class="card mb-3">
            <div class="card-header">
                <div>
                    <h2 class="card-title">"Runs"</h2>
                    <div class="card-subtitle">"auto-refresh every 15 s - transcripts stream while a run is open"</div>
                </div>
            </div>
            <div class="table-responsive">
                <table class="table card-table table-vcenter">
                    <thead><tr><th>"id"</th><th>"source"</th><th>"dry"</th><th>"state"</th><th>"exit"</th><th>"started"</th><th></th></tr></thead>
                    <tbody>
                        {move || if a.runs.get().is_empty() {
                            Either::Left(view! {
                                <tr>
                                    <td colspan="7" class="text-muted">
                                        "no runs yet - "
                                        <a href="#/sync">"start one"</a>
                                    </td>
                                </tr>
                            })
                        } else {
                            Either::Right(view! {
                                <For
                                    each=move || { let mut r = a.runs.get(); r.reverse(); r }
                                    key=move |r| (r.id, r.state.clone(), r.exit)
                                    children=move |r| {
                                        let id = r.id;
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
                                                <td><span class=format!("badge {}", st_badge(&r))>{state}</span></td>
                                                <td>{r.exit.map(|e| e.to_string()).unwrap_or_default()}</td>
                                                <td>{fmt_ts(r.started as i64)}</td>
                                                <td class="text-end">
                                                    <button class="btn btn-sm btn-ghost-primary" on:click=move |_| open(id)>"log"</button>
                                                </td>
                                            </tr>
                                        }
                                    }
                                />
                            })
                        }}
                    </tbody>
                </table>
            </div>
            {move || a.log_open.get().map(|id| view! {
                <div class="card-body">
                    <pre id="run-transcript" class="log">{move || a.log_text.get()}</pre>
                    <div class="text-muted mt-2">
                        {format!("transcript of run {id} (auto-refresh, passwords redacted)")}
                        <button class="btn btn-sm btn-ghost-secondary ms-2" on:click=move |_| a.log_open.set(None)>"close"</button>
                    </div>
                </div>
            })}
        </div>
    }
}

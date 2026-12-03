//! Overview: stat cards + the last runs + the schedule summary. All derived
//! from the signals App polls, so this page adds no further requests.

use crate::pages::StatsRow;
use crate::state::*;
use leptos::either::Either;
use leptos::prelude::*;

#[component]
pub fn OverviewPage() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    view! {
        <StatsRow/>
        <div class="row row-cards">
            <div class="col-lg-7">
                <div class="card">
                    <div class="card-header">
                        <h2 class="card-title">"Last runs"</h2>
                        <div class="card-actions ms-auto">
                            <a href="#/runs" class="btn btn-sm btn-ghost-secondary">"all runs"</a>
                        </div>
                    </div>
                    <div class="table-responsive">
                        <table class="table card-table table-vcenter">
                            <thead><tr><th>"id"</th><th>"source"</th><th>"state"</th><th>"started"</th><th></th></tr></thead>
                            <tbody>
                                {move || {
                                    let mut r = a.runs.get();
                                    r.reverse();
                                    r.truncate(5);
                                    if r.is_empty() {
                                        Either::Left(view! {
                                            <tr>
                                                <td colspan="5" class="text-muted">
                                                    "no runs yet - "
                                                    <a href="#/sync">"start one"</a>
                                                </td>
                                            </tr>
                                        })
                                    } else {
                                        Either::Right(view! {
                                            <For
                                                each=move || {
                                                    let mut r = a.runs.get();
                                                    r.reverse();
                                                    r.truncate(5);
                                                    r
                                                }
                                                key=|r| r.id
                                                children=move |r| {
                                                    let id = r.id;
                                                    let a2 = a;
                                                    let state = if r.state == "done" {
                                                        format!("{} (exit {})", r.state, r.exit.unwrap_or(-1))
                                                    } else {
                                                        r.state.clone()
                                                    };
                                                    view! {
                                                        <tr>
                                                            <td>{r.id}</td>
                                                            <td>{r.source.clone()}</td>
                                                            <td><span class=format!("badge {}", st_badge(&r))>{state}</span></td>
                                                            <td>{fmt_ts(r.started as i64)}</td>
                                                            <td class="text-end">
                                                                <button
                                                                    class="btn btn-sm btn-ghost-primary"
                                                                    on:click=move |_| {
                                                                        a2.log_text.set(String::new());
                                                                        a2.log_open.set(Some(id));
                                                                        goto(a2, Page::Runs);
                                                                    }
                                                                >"log"</button>
                                                            </td>
                                                        </tr>
                                                    }
                                                }
                                            />
                                        })
                                    }
                                }}
                            </tbody>
                        </table>
                    </div>
                </div>
            </div>
            <div class="col-lg-5">
                <div class="card">
                    <div class="card-header">
                        <h2 class="card-title">"Schedules"</h2>
                        <div class="card-actions ms-auto">
                            <a href="#/schedules" class="btn btn-sm btn-ghost-secondary">"manage"</a>
                        </div>
                    </div>
                    <div class="table-responsive">
                        <table class="table card-table table-vcenter">
                            <thead><tr><th>"name"</th><th>"spec"</th><th>"state"</th></tr></thead>
                            <tbody>
                                {move || if a.schedules.get().is_empty() {
                                    Either::Left(view! {
                                        <tr>
                                            <td colspan="3" class="text-muted">
                                                "no schedules - "
                                                <a href="#/schedules">"add one"</a>
                                            </td>
                                        </tr>
                                    })
                                } else {
                                    Either::Right(view! {
                                        <For
                                            each=move || a.schedules.get()
                                            key=|s| s.id
                                            children=move |s| view! {
                                                <tr>
                                                    <td>{s.name.clone()}</td>
                                                    <td><code>{s.spec.clone()}</code></td>
                                                    <td>
                                                        <span class=format!("badge {}", if s.enabled { "bg-success-lt" } else { "bg-secondary-lt" })>
                                                            {if s.enabled { "enabled" } else { "paused" }}
                                                        </span>
                                                    </td>
                                                </tr>
                                            }
                                        />
                                    })
                                }}
                            </tbody>
                        </table>
                    </div>
                </div>
            </div>
        </div>
    }
}

//! Overview: stat tiles + the last runs + the schedule summary. All derived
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
        <div class="cols2">
            <div class="panel">
                <header>
                    <div class="t"><h3>"Last runs"</h3></div>
                    <div class="acts"><a href="#/runs" class="small">"all runs"</a></div>
                </header>
                <div class="tbl">
                    <table>
                        <thead><tr><th>"id"</th><th>"source"</th><th>"state"</th><th>"started"</th><th></th></tr></thead>
                        <tbody>
                            {move || {
                                let mut r = a.runs.get();
                                r.reverse();
                                r.truncate(5);
                                if r.is_empty() {
                                    Either::Left(view! {
                                        <tr>
                                            <td colspan="5" class="empty">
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
                                                        <td><span class=format!("pill {}", st_pill(&r))>{state}</span></td>
                                                        <td>{fmt_dt(r.started as i64)}</td>
                                                        <td class="end">
                                                            <button
                                                                class="small"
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
            <div class="panel">
                <header>
                    <div class="t"><h3>"Schedules"</h3></div>
                    <div class="acts"><a href="#/schedules" class="small">"manage"</a></div>
                </header>
                <div class="tbl">
                    <table>
                        <thead><tr><th>"name"</th><th>"spec"</th><th>"state"</th></tr></thead>
                        <tbody>
                            {move || if a.schedules.get().is_empty() {
                                Either::Left(view! {
                                    <tr>
                                        <td colspan="3" class="empty">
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
                                                    <span class=move || if s.enabled { "pill st-on" } else { "pill st-off" }>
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
    }
}

//! Runs: the full run table plus the live transcript of the selected run.
//! App's global poll refreshes the table (15 s) and streams the open
//! transcript (2 s); this component only renders and wires the buttons.
//! The hash carries a filter (`#/runs`, `#/runs/running`, `#/runs/ok`,
//! `#/runs/bad`) so overview tiles deep-link a filtered view; chips switch it.

use crate::state::*;
use leptos::either::Either;
use leptos::prelude::*;

fn shown(runs: &[Run], f: RunFilter) -> Vec<Run> {
    let mut r: Vec<Run> = runs.to_vec();
    r.reverse();
    r.into_iter()
        .filter(|r| match f {
            RunFilter::All => true,
            RunFilter::Running => r.state != "done",
            RunFilter::Ok => r.state == "done" && r.exit == Some(0),
            RunFilter::Failed => r.state == "done" && r.exit != Some(0),
        })
        .collect()
}

#[component]
pub fn RunsPage() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    let open = move |id: u64| {
        a.log_text.set(String::new());
        a.log_open.set(Some(id));
    };
    let chip = move |f: RunFilter, href: &'static str, label: &'static str| {
        view! {
            <a
                class="chip"
                class:active=move || a.run_filter.get() == f
                href=href
            >
                {label}
                <span class="dim">" ("</span>
                {move || {
                    let all = a.runs.get();
                    match f {
                        RunFilter::All => all.len(),
                        RunFilter::Running => all.iter().filter(|r| r.state != "done").count(),
                        RunFilter::Ok => all
                            .iter()
                            .filter(|r| r.state == "done" && r.exit == Some(0))
                            .count(),
                        RunFilter::Failed => {
                            all.iter().filter(|r| r.state == "done" && r.exit != Some(0)).count()
                        }
                    }
                }}
                <span class="dim">")"</span>
            </a>
        }
    };
    view! {
        <div class="panel">
            <header>
                <div class="t">
                    <h3>"Runs"</h3>
                    <div class="sub">"auto-refresh every 15 s - transcripts stream while a run is open"</div>
                </div>
            </header>
            <div class="body">
                <div class="chips">
                    {chip(RunFilter::All, "#/runs", "all")}
                    {chip(RunFilter::Running, "#/runs/running", "running")}
                    {chip(RunFilter::Ok, "#/runs/ok", "succeeded")}
                    {chip(RunFilter::Failed, "#/runs/bad", "failed")}
                </div>
                <div class="tbl">
                    <table>
                        <thead><tr><th>"id"</th><th>"source"</th><th>"dry"</th><th>"state"</th><th>"exit"</th><th>"started"</th><th></th></tr></thead>
                        <tbody>
                            {move || {
                                let list = shown(&a.runs.get(), a.run_filter.get());
                                if list.is_empty() {
                                    Either::Left(view! {
                                        <tr>
                                            <td colspan="7" class="empty">
                                                {move || if a.run_filter.get() == RunFilter::All {
                                                    "no runs yet - "
                                                } else {
                                                    "no runs match this filter - "
                                                }}
                                                <a href="#/runs">"reset"</a>
                                            </td>
                                        </tr>
                                    })
                                } else {
                                    Either::Right(view! {
                                        <For
                                            each=move || shown(&a.runs.get(), a.run_filter.get())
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
                                                        <td><span class=format!("pill {}", st_pill(&r))>{state}</span></td>
                                                        <td>{r.exit.map(|e| e.to_string()).unwrap_or_default()}</td>
                                                        <td>{fmt_dt(r.started as i64)}</td>
                                                        <td class="end">
                                                            <button class="small" on:click=move |_| open(id)>"log"</button>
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
            {move || a.log_open.get().map(|id| view! {
                <div class="body">
                    <pre id="run-transcript" class="log">{move || a.log_text.get()}</pre>
                    <p class="msg">
                        {format!("transcript of run {id} (auto-refresh, passwords redacted)")}
                        <button class="small" style="margin-left:10px" on:click=move |_| a.log_open.set(None)>"close"</button>
                    </p>
                </div>
            })}
        </div>
    }
}

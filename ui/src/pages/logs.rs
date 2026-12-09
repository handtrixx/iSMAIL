//! Server log: the in-memory event log from /api/logs (boot, run lifecycle,
//! schedule changes, logins, push watches). App polls it while this page is
//! shown; the table sorts by clicking a column header and narrows with a
//! filter box - 300 rows client-side, no server round trips.

use crate::icons::IconSort;
use crate::state::*;
use leptos::either::Either;
use leptos::prelude::*;
use leptos::task::spawn_local;

/// event class for the second column (the message vocabulary is small/stable)
fn event_of(msg: &str) -> &'static str {
    if msg.starts_with("run ") {
        "run"
    } else if msg.starts_with("login") {
        "login"
    } else if msg.starts_with("schedule") {
        "schedule"
    } else if msg.starts_with("server") {
        "server"
    } else if msg.starts_with("push") {
        "push"
    } else if msg.starts_with("settings") {
        "settings"
    } else {
        "event"
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Col {
    Time,
    Event,
    Message,
}

#[component]
pub fn LogsPage() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    let sort_col = RwSignal::new(Col::Time);
    let sort_desc = RwSignal::new(true);
    let filt = RwSignal::new(String::new());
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
    let rows = move || {
        let f = filt.get().to_lowercase();
        let mut v: Vec<(String, String, String)> = a
            .logs
            .get()
            .iter()
            .map(|l| {
                let (ts, msg) = if l.len() > 20 {
                    (l.get(..19).unwrap_or(l), l.get(20..).unwrap_or(""))
                } else {
                    ("", l.as_str())
                };
                (ts.to_string(), event_of(msg).to_string(), msg.to_string())
            })
            .filter(|(ts, ev, msg)| {
                f.is_empty()
                    || ts.to_lowercase().contains(&f)
                    || ev.to_lowercase().contains(&f)
                    || msg.to_lowercase().contains(&f)
            })
            .collect();
        match sort_col.get() {
            Col::Time => v.sort_by(|x, y| x.0.cmp(&y.0)),
            Col::Event => v.sort_by(|x, y| x.1.cmp(&y.1).then_with(|| x.0.cmp(&y.0))),
            Col::Message => v.sort_by(|x, y| x.2.cmp(&y.2)),
        }
        if sort_desc.get() {
            v.reverse();
        }
        v
    };
    let th = move |c: Col, label: &'static str| {
        view! {
            <th>
                <button
                    class="sortbtn"
                    aria-label=move || format!("sort by {label}")
                    on:click=move |_| {
                        if sort_col.get() == c {
                            sort_desc.update(|d| *d = !*d);
                        } else {
                            sort_col.set(c);
                            sort_desc.set(false);
                        }
                    }
                >
                    {label}
                    {move || if sort_col.get() == c {
                        Either::Left(view! { <IconSort/> })
                    } else {
                        Either::Right(view! { <span/> })
                    }}
                </button>
            </th>
        }
    };
    view! {
        <div class="panel">
            <header>
                <div class="t">
                    <h3>"Server log"</h3>
                    <div class="sub">
                        "last 300 events (kept in memory) - run transcripts live under Runs"
                    </div>
                </div>
                <div class="acts"><button class="small" on:click=refresh>"refresh"</button></div>
            </header>
            <div class="body">
                {move || {
                    let e = a.logs_err.get();
                    if e.is_empty() {
                        Either::Right(view! { <div/> })
                    } else {
                        Either::Left(view! { <div class="notice bad" style="margin-bottom:12px">{e}</div> })
                    }
                }}
                <div class="filterrow">
                    <label style="margin:0" for="logfilter">"filter"</label>
                    <input
                        id="logfilter"
                        value=move || filt.get()
                        on:input=move |ev| filt.set(event_target_value(&ev))
                        placeholder="run 3, schedule, login..."
                    />
                    <span class="dim">{move || format!("{} events", a.logs.get().len())}</span>
                </div>
                <div class="tbl">
                    <table>
                        <thead>
                            <tr>
                                {th(Col::Time, "time")}
                                {th(Col::Event, "event")}
                                {th(Col::Message, "message")}
                            </tr>
                        </thead>
                        <tbody>
                            {move || {
                                let v = rows();
                                if v.is_empty() {
                                    Either::Left(view! {
                                        <tr><td colspan="3" class="empty">"no events match"</td></tr>
                                    })
                                } else {
                                    Either::Right(view! {
                                        <For
                                            each=move || rows()
                                            key=move |r| (r.0.clone(), r.2.clone())
                                            children=move |(ts, ev, msg)| view! {
                                                <tr>
                                                    <td class="dim">{ts}</td>
                                                    <td>{ev}</td>
                                                    <td>{msg}</td>
                                                </tr>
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
    }
}

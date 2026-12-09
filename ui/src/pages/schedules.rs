//! Schedules: table (pause/enable, edit, delete as icons) plus add and edit
//! forms. v0.11: frequency is a friendly select (push, 5/10/20/30 minutes,
//! 1 hour, daily, weekly) instead of a cron text field; legacy cron specs keep
//! working and show up as "custom". Last fire prints as YYYY-MM-DD HH:MM:SS.

use crate::icons::{IconPause, IconPencil, IconPlay, IconTrash};
use crate::state::*;
use leptos::either::Either;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

const FREQS: [(&str, &str); 8] = [
    ("push", "push (IDLE)"),
    ("5m", "every 5 minutes"),
    ("10m", "every 10 minutes"),
    ("20m", "every 20 minutes"),
    ("30m", "every 30 minutes"),
    ("1h", "every 1 hour"),
    ("daily", "daily"),
    ("weekly", "weekly"),
];

const DOWS: [(&str, &str); 7] = [
    ("sun", "sunday"),
    ("mon", "monday"),
    ("tue", "tuesday"),
    ("wed", "wednesday"),
    ("thu", "thursday"),
    ("fri", "friday"),
    ("sat", "saturday"),
];

/// split a stored spec into (select value, time, weekday, custom text)
fn split_spec(spec: &str) -> (String, String, String, String) {
    if spec == "push" {
        return ("push".into(), String::new(), String::new(), String::new());
    }
    if matches!(spec, "5m" | "10m" | "20m" | "30m" | "1h") {
        return (spec.into(), String::new(), String::new(), String::new());
    }
    if let Some(rest) = spec.strip_prefix("daily") {
        let t = rest.trim_start_matches('@');
        return (
            "daily".into(),
            if t.is_empty() {
                "03:00".into()
            } else {
                t.into()
            },
            String::new(),
            String::new(),
        );
    }
    if let Some(rest) = spec.strip_prefix("weekly") {
        let rest = rest.trim_start_matches(':');
        return match rest.split_once('@') {
            Some((d, t)) => ("weekly".into(), t.to_string(), d.to_string(), String::new()),
            None if rest.is_empty() => {
                ("weekly".into(), "03:00".into(), "sun".into(), String::new())
            }
            None => (
                "weekly".into(),
                "03:00".into(),
                rest.to_string(),
                String::new(),
            ),
        };
    }
    (
        "custom".into(),
        String::new(),
        String::new(),
        spec.to_string(),
    )
}

fn compose(sel: &str, time: &str, dow: &str, custom: &str) -> String {
    let t = if time.is_empty() { "03:00" } else { time };
    match sel {
        "daily" => format!("daily@{t}"),
        "weekly" => format!("weekly:{}@{t}", if dow.is_empty() { "sun" } else { dow }),
        "custom" => custom.to_string(),
        other => other.to_string(),
    }
}

/// frequency select plus the conditional time / weekday / raw-spec inputs;
/// every change re-composes the canonical spec string into `spec`
#[component]
fn ScheduleSpec(
    spec: RwSignal<String>,
    time: RwSignal<String>,
    dow: RwSignal<String>,
    custom: RwSignal<String>,
) -> impl IntoView {
    let (s0, t0, d0, c0) = split_spec(&spec.get_untracked());
    let (s0, t0, d0) = (
        s0.clone(),
        if t0.is_empty() && (s0 == "daily" || s0 == "weekly") {
            "03:00".to_string()
        } else {
            t0
        },
        if d0.is_empty() && s0 == "weekly" {
            "sun".to_string()
        } else {
            d0
        },
    );
    spec.set(compose(&s0, &t0, &d0, &c0));
    let sel = RwSignal::new(s0);
    let emit = { move || spec.set(compose(&sel.get(), &time.get(), &dow.get(), &custom.get())) };
    view! {
        <div class="pair">
            <div class="field">
                <label>"frequency"</label>
                <select
                    prop:value=move || sel.get()
                    on:change=move |ev| {
                        sel.set(event_target_value(&ev));
                        emit();
                    }
                >
                    {FREQS
                        .iter()
                        .map(|(v, l)| view! { <option value=*v>{*l}</option> })
                        .collect_view()}
                    <option value="custom">"custom (raw spec)"</option>
                </select>
            </div>
            {move || match sel.get().as_str() {
                "daily" | "weekly" => Either::Left(view! {
                    <div class="field">
                        <label>"at"</label>
                        <input
                            type="time"
                            value=move || time.get()
                            on:input=move |ev| {
                                time.set(event_target_value(&ev));
                                emit();
                            }
                        />
                    </div>
                }),
                _ => Either::Right(view! { <div/> }),
            }}
            {move || if sel.get() == "weekly" {
                Either::Left(view! {
                    <div class="field">
                        <label>"weekday"</label>
                        <select
                            prop:value=move || dow.get()
                            on:change=move |ev| {
                                dow.set(event_target_value(&ev));
                                emit();
                            }
                        >
                            {DOWS
                                .iter()
                                .map(|(v, l)| view! { <option value=*v>{*l}</option> })
                                .collect_view()}
                        </select>
                    </div>
                })
            } else {
                Either::Right(view! { <div/> })
            }}
            {move || if sel.get() == "custom" {
                Either::Left(view! {
                    <div class="field">
                        <label>"spec (5-field cron or friendly)"</label>
                        <input
                            value=move || custom.get()
                            placeholder="30 2 * * *"
                            on:input=move |ev| {
                                custom.set(event_target_value(&ev));
                                emit();
                            }
                        />
                    </div>
                })
            } else {
                Either::Right(view! { <div/> })
            }}
        </div>
    }
}

/// the edit form's signals as one Copy struct: rows and the reactive edit
/// panel hand it around freely (closures over non-Copy state do not compose)
#[derive(Clone, Copy)]
struct EditForm {
    editing: RwSignal<Option<u64>>,
    name: RwSignal<String>,
    spec: RwSignal<String>,
    time: RwSignal<String>,
    dow: RwSignal<String>,
    custom: RwSignal<String>,
    opts: RwSignal<String>,
    msg: RwSignal<String>,
    bad: RwSignal<bool>,
}

fn start_edit(f: &EditForm, s: &Sched) {
    let (sel, t, d, c) = split_spec(&s.spec);
    f.editing.set(Some(s.id));
    f.name.set(s.name.clone());
    f.spec.set(sel);
    f.time.set(t);
    f.dow.set(d);
    f.custom.set(c);
    f.opts
        .set(serde_json::to_string_pretty(&s.options).unwrap_or_default());
    f.msg.set(String::new());
    f.bad.set(false);
}

fn save_edit(a: Api, f: &EditForm, id: u64) {
    f.msg.set(String::new());
    f.bad.set(false);
    let raw = f.opts.get();
    let src = if raw.trim().is_empty() {
        "{}".to_string()
    } else {
        raw
    };
    let opts: Value = match serde_json::from_str(&src) {
        Ok(v) => v,
        Err(e) => {
            f.msg.set(format!("options: {e}"));
            f.bad.set(true);
            return;
        }
    };
    let body = json!({ "name": f.name.get(), "spec": f.spec.get(), "options": opts });
    // signals copied out: the async block must own 'static state, not &EditForm
    let (editing, msg, bad) = (f.editing, f.msg, f.bad);
    spawn_local(async move {
        match api_text("POST", &format!("/api/schedules/{id}"), Some(body)).await {
            Ok(_) => {
                editing.set(None);
                refresh_schedules(a).await;
            }
            Err(e) => {
                msg.set(e);
                bad.set(true);
            }
        }
    });
}

#[component]
pub fn SchedulesPage() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    // add form
    let aname = RwSignal::new(String::new());
    let (aspec, atime, adow, acustom) = (
        RwSignal::new(String::new()),
        RwSignal::new(String::new()),
        RwSignal::new(String::new()),
        RwSignal::new(String::new()),
    );
    let aopts = RwSignal::new(String::new());
    let amsg = RwSignal::new(String::new());
    let abad = RwSignal::new(false);
    // edit form
    let ef = EditForm {
        editing: RwSignal::new(None),
        name: RwSignal::new(String::new()),
        spec: RwSignal::new(String::new()),
        time: RwSignal::new(String::new()),
        dow: RwSignal::new(String::new()),
        custom: RwSignal::new(String::new()),
        opts: RwSignal::new(String::new()),
        msg: RwSignal::new(String::new()),
        bad: RwSignal::new(false),
    };

    let add = move |_| {
        amsg.set(String::new());
        abad.set(false);
        let raw = aopts.get();
        let src = if raw.trim().is_empty() {
            "{}".to_string()
        } else {
            raw
        };
        let opts: Value = match serde_json::from_str(&src) {
            Ok(v) => v,
            Err(e) => {
                amsg.set(format!("options: {e}"));
                abad.set(true);
                return;
            }
        };
        let body = json!({ "name": aname.get(), "spec": aspec.get(), "options": opts });
        spawn_local(async move {
            match api_text("POST", "/api/schedules", Some(body)).await {
                Ok(_) => {
                    amsg.set("added".into());
                    aname.set(String::new());
                    aspec.set(String::new());
                    aopts.set(String::new());
                    refresh_schedules(a).await;
                }
                Err(e) => {
                    amsg.set(e);
                    abad.set(true);
                }
            }
        });
    };

    view! {
        <div class="panel">
            <header>
                <div class="t">
                    <h3>"Schedules"</h3>
                    <div class="sub">
                        "evaluated in-process, no host crons - push schedules watch the source INBOX (IDLE)"
                    </div>
                </div>
            </header>
            <div class="tbl">
                <table>
                    <thead><tr><th>"id"</th><th>"name"</th><th>"frequency"</th><th>"enabled"</th><th>"last fire"</th><th></th></tr></thead>
                    <tbody>
                        {move || if a.schedules.get().is_empty() {
                            Either::Left(view! {
                                <tr><td colspan="6" class="empty">"no schedules yet - add one below"</td></tr>
                            })
                        } else {
                            Either::Right(view! {
                                <For
                                    each=move || a.schedules.get()
                                    key=move |s| (s.id, s.name.clone(), s.spec.clone(), s.enabled, s.last_fire)
                                    children=move |s| {
                                        let (id, enabled) = (s.id, s.enabled);
                                        let toggle = move |_| {
                                            spawn_local(async move {
                                                let _ = api_text("POST", &format!("/api/schedules/{id}"), Some(json!({"enabled": !enabled}))).await;
                                                refresh_schedules(a).await;
                                            });
                                        };
                                        let del = move |_| {
                                            let ok = web_sys::window()
                                                .and_then(|w| w.confirm_with_message(&format!("delete schedule {id}?")).ok())
                                                .unwrap_or(false);
                                            if !ok { return; }
                                            spawn_local(async move {
                                                let _ = api_text("DELETE", &format!("/api/schedules/{id}"), None).await;
                                                refresh_schedules(a).await;
                                            });
                                        };
                                        let s_for_edit = s.clone();
                                        let edit = move |_| start_edit(&ef, &s_for_edit);
                                        let (cls, txt) =
                                            if enabled { ("pill st-on", "enabled") } else { ("pill st-off", "paused") };
                                        view! {
                                            <tr>
                                                <td>{id}</td>
                                                <td>{s.name.clone()}</td>
                                                <td>{spec_label(&s.spec)}</td>
                                                <td><span class=cls>{txt}</span></td>
                                                <td>{if s.last_fire > 0 { fmt_dt(s.last_fire * 60) } else { "-".into() }}</td>
                                                <td class="end">
                                                    <button class="icon" aria-label=if enabled { "pause schedule" } else { "enable schedule" } on:click=toggle>
                                                        {if enabled { Either::Left(view! { <IconPause/> }) } else { Either::Right(view! { <IconPlay/> }) }}
                                                    </button>
                                                    <button class="icon" aria-label="edit schedule" on:click=edit><IconPencil/></button>
                                                    <button class="icon danger" aria-label="delete schedule" on:click=del><IconTrash/></button>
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
        </div>
        {move || ef.editing.get().map(|id| view! {
            <div class="panel">
                <header>
                    <div class="t">
                        <h3>{format!("Edit schedule #{id}")}</h3>
                    </div>
                    <div class="acts">
                        <button class="small" on:click=move |_| ef.editing.set(None)>"cancel"</button>
                    </div>
                </header>
                <div class="body">
                    <div class="field">
                        <label>"name"</label>
                        <input value=move || ef.name.get() on:input=move |ev| ef.name.set(event_target_value(&ev))/>
                    </div>
                    <ScheduleSpec spec=ef.spec time=ef.time dow=ef.dow custom=ef.custom/>
                    <label>"sync options (same JSON body as the ad-hoc sync form)"</label>
                    <textarea prop:value=move || ef.opts.get() on:input=move |ev| ef.opts.set(event_target_value(&ev))></textarea>
                    <div class="row mt">
                        <button class="pri" on:click=move |_| save_edit(a, &ef, id)>"Save schedule"</button>
                        <span class=move || if ef.bad.get() { "msg bad" } else { "msg" }>{move || ef.msg.get()}</span>
                    </div>
                </div>
            </div>
        })}
        <div class="panel">
            <header>
                <div class="t">
                    <h3>"Add schedule"</h3>
                </div>
            </header>
            <div class="body">
                <div class="field">
                    <label>"name"</label>
                    <input value=move || aname.get() on:input=move |ev| aname.set(event_target_value(&ev)) placeholder="nightly"/>
                </div>
                <ScheduleSpec spec=aspec time=atime dow=adow custom=acustom/>
                <label>"sync options (same JSON body as the ad-hoc sync form)"</label>
                <textarea
                    prop:value=move || aopts.get()
                    on:input=move |ev| aopts.set(event_target_value(&ev))
                    placeholder="{\"host1\":\"imap.gmail.com\",\"gmail1\":true,\"user1\":\"...\",\"password1\":\"...\"}"
                ></textarea>
                <div class="row mt">
                    <button class="pri" on:click=add>"Add schedule"</button>
                    <span class=move || if abad.get() { "msg bad" } else { "msg" }>{move || amsg.get()}</span>
                </div>
            </div>
        </div>
    }
}

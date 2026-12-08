//! Schedules: cron table (enable/disable/delete) plus the add form.

use crate::state::*;
use leptos::either::Either;
use leptos::html::{Input, Textarea};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

#[component]
pub fn SchedulesPage() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    let sname = NodeRef::<Input>::new();
    let sspec = NodeRef::<Input>::new();
    let sopts = NodeRef::<Textarea>::new();
    let msg = RwSignal::new(String::new());
    let bad = RwSignal::new(false);

    let add = move |_| {
        msg.set(String::new());
        bad.set(false);
        let raw = sopts.get().map(|e| e.value()).unwrap_or_default();
        let opts: Value = match serde_json::from_str(if raw.trim().is_empty() {
            "{}"
        } else {
            raw.trim()
        }) {
            Ok(v) => v,
            Err(e) => {
                msg.set(format!("options: {e}"));
                bad.set(true);
                return;
            }
        };
        let body = json!({ "name": val(&sname), "spec": val(&sspec), "options": opts });
        spawn_local(async move {
            match api_text("POST", "/api/schedules", Some(body)).await {
                Ok(_) => {
                    msg.set("added".into());
                    refresh_schedules(a).await;
                }
                Err(e) => {
                    msg.set(e);
                    bad.set(true);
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
                        "cron: min hour dom mon dow, local time - evaluated in-process, no host crons"
                    </div>
                </div>
            </header>
            <div class="tbl">
                <table>
                    <thead><tr><th>"id"</th><th>"name"</th><th>"spec"</th><th>"enabled"</th><th>"last fire"</th><th></th></tr></thead>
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
                                        let a2 = a;
                                        let toggle = move |_| {
                                            spawn_local(async move {
                                                let _ = api_text("POST", &format!("/api/schedules/{id}"), Some(json!({"enabled": !enabled}))).await;
                                                refresh_schedules(a2).await;
                                            });
                                        };
                                        let del = move |_| {
                                            let ok = web_sys::window()
                                                .and_then(|w| w.confirm_with_message(&format!("delete schedule {id}?")).ok())
                                                .unwrap_or(false);
                                            if !ok { return; }
                                            spawn_local(async move {
                                                let _ = api_text("DELETE", &format!("/api/schedules/{id}"), None).await;
                                                refresh_schedules(a2).await;
                                            });
                                        };
                                        view! {
                                            <tr>
                                                <td>{id}</td>
                                                <td>{s.name.clone()}</td>
                                                <td><code>{s.spec.clone()}</code></td>
                                                <td>
                                                    <span class=move || if enabled { "pill st-on" } else { "pill st-off" }>
                                                        {if enabled { "enabled" } else { "paused" }}
                                                    </span>
                                                </td>
                                                <td>{if s.last_fire > 0 { fmt_ts(s.last_fire * 60) } else { "-".into() }}</td>
                                                <td class="end">
                                                    <button class="small" on:click=toggle>
                                                        {if enabled { "disable" } else { "enable" }}
                                                    </button>
                                                    <button class="danger small" on:click=del>"delete"</button>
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
            <div class="body">
                <div class="pair">
                    <div class="field">
                        <label>"name"</label>
                        <input node_ref=sname placeholder="nightly"/>
                    </div>
                    <div class="field">
                        <label>"cron spec"</label>
                        <input node_ref=sspec placeholder="30 2 * * *"/>
                    </div>
                </div>
                <label>"sync options (same JSON body as the ad-hoc sync form)"</label>
                <textarea
                    node_ref=sopts
                    placeholder="{\"host1\":\"imap.gmail.com\",\"gmail1\":true,\"user1\":\"...\",\"password1\":\"...\"}"
                ></textarea>
                <div class="row mt">
                    <button class="pri" on:click=add>"Add schedule"</button>
                    <span class=move || if bad.get() { "msg bad" } else { "msg" }>{move || msg.get()}</span>
                </div>
            </div>
        </div>
    }
}

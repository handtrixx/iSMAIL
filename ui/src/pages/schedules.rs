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
        <div class="card mb-3">
            <div class="card-header">
                <div>
                    <h2 class="card-title">"Schedules"</h2>
                    <div class="card-subtitle">
                        "cron: min hour dom mon dow, local time - evaluated in-process, no host crons"
                    </div>
                </div>
            </div>
            <div class="table-responsive">
                <table class="table card-table table-vcenter">
                    <thead><tr><th>"id"</th><th>"name"</th><th>"spec"</th><th>"enabled"</th><th>"last fire"</th><th></th></tr></thead>
                    <tbody>
                        {move || if a.schedules.get().is_empty() {
                            Either::Left(view! {
                                <tr><td colspan="6" class="text-muted">"no schedules yet - add one below"</td></tr>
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
                                                    <span class=format!("badge {}", if enabled { "bg-success-lt" } else { "bg-secondary-lt" })>
                                                        {if enabled { "enabled" } else { "paused" }}
                                                    </span>
                                                </td>
                                                <td>{if s.last_fire > 0 { fmt_ts(s.last_fire * 60) } else { "-".into() }}</td>
                                                <td class="text-end">
                                                    <button class="btn btn-sm btn-ghost-secondary" on:click=toggle>
                                                        {if enabled { "disable" } else { "enable" }}
                                                    </button>
                                                    <button class="btn btn-sm btn-outline-danger ms-1" on:click=del>"delete"</button>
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
            <div class="card-body">
                <div class="row g-2">
                    <div class="col-md-5 mb-2">
                        <label class="form-label">"name"</label>
                        <input class="form-control" node_ref=sname placeholder="nightly"/>
                    </div>
                    <div class="col-md-4 mb-2">
                        <label class="form-label">"cron spec"</label>
                        <input class="form-control" node_ref=sspec placeholder="30 2 * * *"/>
                    </div>
                </div>
                <label class="form-label mt-2">"sync options (same JSON body as the ad-hoc sync form)"</label>
                <textarea
                    class="form-control mono"
                    node_ref=sopts
                    placeholder="{\"host1\":\"imap.gmail.com\",\"gmail1\":true,\"user1\":\"...\",\"password1\":\"...\"}"
                ></textarea>
                <div class="d-flex align-items-center gap-3 mt-3">
                    <button class="btn btn-primary" on:click=add>"Add schedule"</button>
                    <span class=move || if bad.get() { "text-danger" } else { "text-muted" }>{move || msg.get()}</span>
                </div>
            </div>
        </div>
    }
}

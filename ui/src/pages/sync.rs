//! Ad-hoc sync form. On success it jumps straight to the Runs page with the
//! new run's transcript open - the fastest path from "start" to "watch it".

use crate::state::*;
use leptos::html::{Input, Textarea};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Map, Value};

#[component]
pub fn SyncPage() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    // text/textarea refs (uncontrolled, read on submit)
    let (h1, p1, u1, w1) = (
        NodeRef::<Input>::new(),
        NodeRef::<Input>::new(),
        NodeRef::<Input>::new(),
        NodeRef::<Input>::new(),
    );
    let (h2, p2, u2, w2) = (
        NodeRef::<Input>::new(),
        NodeRef::<Input>::new(),
        NodeRef::<Input>::new(),
        NodeRef::<Input>::new(),
    );
    let extra = NodeRef::<Textarea>::new();
    // checkbox defaults mirror the imapsync sane defaults
    let ssl1 = RwSignal::new(true);
    let ssl2 = RwSignal::new(true);
    let gmail1 = RwSignal::new(false);
    let gmail2 = RwSignal::new(false);
    let dry = RwSignal::new(true);
    let sid = RwSignal::new(true);
    let nfs = RwSignal::new(true);
    let del1 = RwSignal::new(false);
    let msg = RwSignal::new(String::new());
    let bad = RwSignal::new(false);

    let start = move |_| {
        msg.set(String::new());
        bad.set(false);
        let mut s = Map::new();
        for (k, r) in [
            ("host1", &h1),
            ("user1", &u1),
            ("password1", &w1),
            ("host2", &h2),
            ("user2", &u2),
            ("password2", &w2),
        ] {
            let v = val(r);
            if !v.is_empty() {
                s.insert(k.into(), json!(v));
            }
        }
        for (k, r) in [("port1", &p1), ("port2", &p2)] {
            if let Ok(n) = val(r).parse::<u32>() {
                s.insert(k.into(), json!(n));
            }
        }
        s.insert("ssl1".into(), json!(ssl1.get()));
        s.insert("ssl2".into(), json!(ssl2.get()));
        if gmail1.get() {
            s.insert("gmail1".into(), json!(true));
        }
        if gmail2.get() {
            s.insert("gmail2".into(), json!(true));
        }
        if dry.get() {
            s.insert("dry".into(), json!(true));
        }
        if sid.get() {
            s.insert("syncinternaldates".into(), json!(true));
        }
        if nfs.get() {
            s.insert("nofoldersizes".into(), json!(true));
        }
        if del1.get() {
            s.insert("delete1".into(), json!(true));
        }
        // raw JSON extras merge over the form (any CLI flag)
        let raw = extra.get().map(|e| e.value()).unwrap_or_default();
        let raw = raw.trim().to_string();
        if !raw.is_empty() {
            match serde_json::from_str::<Value>(&raw) {
                Ok(Value::Object(m)) => s.extend(m),
                Ok(_) => {
                    msg.set("extras must be a JSON object".into());
                    bad.set(true);
                    return;
                }
                Err(e) => {
                    msg.set(format!("extras: {e}"));
                    bad.set(true);
                    return;
                }
            }
        }
        spawn_local(async move {
            match api_json::<Value>("POST", "/api/sync", Some(Value::Object(s))).await {
                Ok(v) => {
                    refresh_runs(a).await;
                    // straight to the live transcript of the new run
                    if let Some(id) = v.get("run_id").and_then(Value::as_u64) {
                        a.log_text.set(String::new());
                        a.log_open.set(Some(id));
                        goto(a, Page::Runs);
                    }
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
                    <h2 class="card-title">"Ad-hoc sync"</h2>
                    <div class="card-subtitle">
                        "same options as the CLI - the JSON body is validated against the flags.json contract"
                    </div>
                </div>
            </div>
            <div class="card-body">
                <div class="row g-4">
                    <div class="col-md-6">
                        <h3 class="h6 text-uppercase text-muted mb-2">"source (host1)"</h3>
                        <div class="row g-2">
                            <div class="col-8 mb-2">
                                <label class="form-label">"host1"</label>
                                <input class="form-control" node_ref=h1/>
                            </div>
                            <div class="col-4 mb-2">
                                <label class="form-label">"port1"</label>
                                <input class="form-control" node_ref=p1 placeholder="993"/>
                            </div>
                            <div class="col-6 mb-2">
                                <label class="form-label">"user1"</label>
                                <input class="form-control" node_ref=u1/>
                            </div>
                            <div class="col-6 mb-2">
                                <label class="form-label">"password1"</label>
                                <input class="form-control" node_ref=w1 type="password"/>
                            </div>
                        </div>
                        <div class="d-flex gap-3 mt-2">
                            <label class="form-check">
                                <input class="form-check-input" type="checkbox" checked=move || ssl1.get() on:change=move |ev| ssl1.set(event_target_checked(&ev))/>
                                <span class="form-check-label">"ssl1"</span>
                            </label>
                            <label class="form-check">
                                <input class="form-check-input" type="checkbox" on:change=move |ev| gmail1.set(event_target_checked(&ev))/>
                                <span class="form-check-label">"gmail1"</span>
                            </label>
                        </div>
                    </div>
                    <div class="col-md-6">
                        <h3 class="h6 text-uppercase text-muted mb-2">"destination (host2)"</h3>
                        <div class="row g-2">
                            <div class="col-8 mb-2">
                                <label class="form-label">"host2"</label>
                                <input class="form-control" node_ref=h2/>
                            </div>
                            <div class="col-4 mb-2">
                                <label class="form-label">"port2"</label>
                                <input class="form-control" node_ref=p2 placeholder="993"/>
                            </div>
                            <div class="col-6 mb-2">
                                <label class="form-label">"user2"</label>
                                <input class="form-control" node_ref=u2/>
                            </div>
                            <div class="col-6 mb-2">
                                <label class="form-label">"password2"</label>
                                <input class="form-control" node_ref=w2 type="password"/>
                            </div>
                        </div>
                        <div class="d-flex gap-3 mt-2">
                            <label class="form-check">
                                <input class="form-check-input" type="checkbox" checked=move || ssl2.get() on:change=move |ev| ssl2.set(event_target_checked(&ev))/>
                                <span class="form-check-label">"ssl2"</span>
                            </label>
                            <label class="form-check">
                                <input class="form-check-input" type="checkbox" on:change=move |ev| gmail2.set(event_target_checked(&ev))/>
                                <span class="form-check-label">"gmail2"</span>
                            </label>
                        </div>
                    </div>
                </div>
                <div class="d-flex flex-wrap gap-3 mt-4">
                    <label class="form-check">
                        <input class="form-check-input" type="checkbox" checked=move || dry.get() on:change=move |ev| dry.set(event_target_checked(&ev))/>
                        <span class="form-check-label">"dry"</span>
                    </label>
                    <label class="form-check">
                        <input class="form-check-input" type="checkbox" checked=move || sid.get() on:change=move |ev| sid.set(event_target_checked(&ev))/>
                        <span class="form-check-label">"syncinternaldates"</span>
                    </label>
                    <label class="form-check">
                        <input class="form-check-input" type="checkbox" checked=move || nfs.get() on:change=move |ev| nfs.set(event_target_checked(&ev))/>
                        <span class="form-check-label">"nofoldersizes"</span>
                    </label>
                    <label class="form-check">
                        <input class="form-check-input" type="checkbox" on:change=move |ev| del1.set(event_target_checked(&ev))/>
                        <span class="form-check-label text-danger">"delete1 (dangerous)"</span>
                    </label>
                </div>
                <label class="form-label mt-3">
                    "extra options (raw JSON, merged over the form - any CLI flag, e.g. "
                    <code>"{\"exclude\":[\"m{Werbung}\"]}"</code>
                    ")"
                </label>
                <textarea class="form-control mono" node_ref=extra placeholder="{}"></textarea>
                <div class="d-flex align-items-center gap-3 mt-3">
                    <button class="btn btn-primary" on:click=start>"Start run"</button>
                    <span class=move || if bad.get() { "text-danger" } else { "text-muted" }>{move || msg.get()}</span>
                </div>
            </div>
        </div>
    }
}

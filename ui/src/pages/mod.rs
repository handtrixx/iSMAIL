//! Dashboard pages, one module per sidebar entry. Components here assume the
//! Shell already gates authentication.

pub mod logs;
pub mod overview;
pub mod runs;
pub mod schedules;
pub mod settings;
pub mod sync;

use crate::state::*;
use leptos::prelude::*;

/// Stat cards on the Overview page: derived from the polled signals (App's
/// 15 s refresh), so they cost no extra requests.
#[component]
pub fn StatsRow() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    view! {
        <div class="row row-cards mb-3">
            <div class="col-sm-6 col-lg-3">
                <div class="card">
                    <div class="card-body">
                        <div class="subheader">"runs total"</div>
                        <div class="h1 mb-0 mt-1">{move || a.runs.get().len()}</div>
                    </div>
                </div>
            </div>
            <div class="col-sm-6 col-lg-3">
                <div class="card">
                    <div class="card-body">
                        <div class="subheader">"succeeded"</div>
                        <div class="h1 mb-0 mt-1 text-success">
                            {move || a.runs.get().iter().filter(|r| r.state == "done" && r.exit == Some(0)).count()}
                        </div>
                    </div>
                </div>
            </div>
            <div class="col-sm-6 col-lg-3">
                <div class="card">
                    <div class="card-body">
                        <div class="subheader">"failed / running"</div>
                        <div class="h1 mb-0 mt-1">
                            <span class="text-danger">
                                {move || a.runs.get().iter().filter(|r| r.state == "done" && r.exit != Some(0)).count()}
                            </span>
                            <span class="text-muted">" / "</span>
                            <span class="text-yellow">
                                {move || a.runs.get().iter().filter(|r| r.state != "done").count()}
                            </span>
                        </div>
                    </div>
                </div>
            </div>
            <div class="col-sm-6 col-lg-3">
                <div class="card">
                    <div class="card-body">
                        <div class="subheader">"schedules enabled"</div>
                        <div class="h1 mb-0 mt-1">
                            {move || {
                                let s = a.schedules.get();
                                let en = s.iter().filter(|x| x.enabled).count();
                                format!("{en} / {}", s.len())
                            }}
                        </div>
                    </div>
                </div>
            </div>
        </div>
    }
}

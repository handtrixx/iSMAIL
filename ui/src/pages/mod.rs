//! Dashboard pages, one module per rail entry. Components here assume the
//! Shell already gates authentication.

pub mod logs;
pub mod overview;
pub mod runs;
pub mod schedules;
pub mod settings;
pub mod sync;

use crate::state::*;
use leptos::prelude::*;

/// Stat tiles on the Overview page: derived from the polled signals (App's
/// 15 s refresh), so they cost no extra requests.
#[component]
pub fn StatsRow() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    view! {
        <div class="stats">
            <div class="stat">
                <div class="lbl">"runs total"</div>
                <div class="num">{move || a.runs.get().len()}</div>
            </div>
            <div class="stat">
                <div class="lbl">"succeeded"</div>
                <div class="num t-catch">
                    {move || a.runs.get().iter().filter(|r| r.state == "done" && r.exit == Some(0)).count()}
                </div>
            </div>
            <div class="stat">
                <div class="lbl">"failed / running"</div>
                <div class="num">
                    <span class="t-reef">
                        {move || a.runs.get().iter().filter(|r| r.state == "done" && r.exit != Some(0)).count()}
                    </span>
                    <span class="dim">" / "</span>
                    <span class="t-sea">
                        {move || a.runs.get().iter().filter(|r| r.state != "done").count()}
                    </span>
                </div>
            </div>
            <div class="stat">
                <div class="lbl">"schedules enabled"</div>
                <div class="num">
                    {move || {
                        let s = a.schedules.get();
                        let en = s.iter().filter(|x| x.enabled).count();
                        format!("{en} / {}", s.len())
                    }}
                </div>
            </div>
        </div>
    }
}

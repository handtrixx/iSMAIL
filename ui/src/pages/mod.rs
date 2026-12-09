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
    // every tile deep-links the page its number describes (filtered where the
    // number is a filtered count)
    view! {
        <div class="stats">
            <a class="stat" href="#/runs">
                <div class="lbl">"runs total"</div>
                <div class="num">{move || a.runs.get().len()}</div>
            </a>
            <a class="stat" href="#/runs/ok">
                <div class="lbl">"succeeded"</div>
                <div class="num t-catch">
                    {move || a.runs.get().iter().filter(|r| r.state == "done" && r.exit == Some(0)).count()}
                </div>
            </a>
            <div class="stat">
                <div class="lbl">"failed / running"</div>
                <div class="num">
                    <a class="tlink t-reef" href="#/runs/bad">
                        {move || a.runs.get().iter().filter(|r| r.state == "done" && r.exit != Some(0)).count()}
                    </a>
                    <span class="dim">" / "</span>
                    <a class="tlink t-sea" href="#/runs/running">
                        {move || a.runs.get().iter().filter(|r| r.state != "done").count()}
                    </a>
                </div>
            </div>
            <a class="stat" href="#/schedules">
                <div class="lbl">"schedules enabled"</div>
                <div class="num">
                    {move || {
                        let s = a.schedules.get();
                        let en = s.iter().filter(|x| x.enabled).count();
                        format!("{en} / {}", s.len())
                    }}
                </div>
            </a>
        </div>
    }
}

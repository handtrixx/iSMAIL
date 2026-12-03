//! Login view (classic username/password and/or OIDC), shown whenever the
//! session is missing or expired. Full-screen card: the dashboard shell is
//! not rendered until authenticated.

use crate::state::*;
use leptos::either::Either;
use leptos::html::Input;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

/// classic login: read the (uncontrolled) inputs, POST /api/login, flip to the
/// app on success. Used by both the button click and the Enter key.
fn do_login(a: Api, u: &NodeRef<Input>, p: &NodeRef<Input>, msg: RwSignal<String>) {
    let user = val(u);
    let pass = p.get().map(|e| e.value()).unwrap_or_default();
    msg.set("signing in...".into());
    spawn_local(async move {
        match api_json::<Value>(
            "POST",
            "/api/login",
            Some(json!({"user": user.clone(), "password": pass})),
        )
        .await
        {
            Ok(_) => {
                a.me.set(user);
                a.authed.set(true);
            }
            Err(e) => msg.set(e),
        }
    });
}

#[component]
pub fn LoginView() -> impl IntoView {
    let a = use_context::<Api>().unwrap();
    let (u, p) = (NodeRef::<Input>::new(), NodeRef::<Input>::new());
    let msg = RwSignal::new(String::new());
    view! {
        <div class="page">
            <div class="page-wrapper">
                <div class="page-body">
                    <div class="container-xl">
                        <div class="row justify-content-center">
                            <div class="col col-md-8 col-lg-5">
                                <div class="card mt-5">
                                    <div class="card-body">
                                        <div class="d-flex align-items-center mb-3">
                                            <span class="h2 mb-0">"iSMAIL"</span>
                                            <span class="text-muted ms-2">"operations"</span>
                                        </div>
                                        <h2 class="card-title">"Sign in"</h2>
                                        {move || if a.classic_on.get() {
                                            Either::Left(view! {
                                                <div class="mb-3">
                                                    <label class="form-label">"username"</label>
                                                    <input class="form-control" node_ref=u placeholder="username" prop:autocomplete="username"/>
                                                </div>
                                                <div class="mb-3">
                                                    <label class="form-label">"password"</label>
                                                    <input
                                                        class="form-control"
                                                        type="password"
                                                        node_ref=p
                                                        placeholder="password"
                                                        prop:autocomplete="current-password"
                                                        on:keydown=move |ev| {
                                                            if ev.key() == "Enter" {
                                                                do_login(a, &u, &p, msg);
                                                            }
                                                        }
                                                    />
                                                </div>
                                                <button class="btn btn-primary w-100" on:click=move |_| do_login(a, &u, &p, msg)>"login"</button>
                                            })
                                        } else {
                                            Either::Right(view! { <div/> })
                                        }}
                                        {move || if a.oidc_on.get() {
                                            Either::Left(view! {
                                                <a href="/api/oidc/start" class="btn btn-azure w-100 mt-2">
                                                    "sign in with the identity provider"
                                                </a>
                                            })
                                        } else {
                                            Either::Right(view! { <div/> })
                                        }}
                                        // neither form available: almost always a plain --serve without
                                        // login flags (or a token-only server the browser can't use), so
                                        // say so instead of leaving an empty card
                                        {move || if !a.classic_on.get() && !a.oidc_on.get() {
                                            Either::Left(view! {
                                                <div class="alert alert-info mb-0">
                                                    "No UI login is configured on this server. Start it with "
                                                    <code>"--authuser <u> --authpassfile <f>"</code>
                                                    " or the OIDC flags. A bearer token ("
                                                    <code>"--apitoken"</code>
                                                    ") authenticates scripts only - a browser cannot send it."
                                                </div>
                                            })
                                        } else {
                                            Either::Right(view! { <div/> })
                                        }}
                                        <div class="text-muted mt-3">{move || msg.get()}</div>
                                    </div>
                                </div>
                            </div>
                        </div>
                    </div>
                </div>
            </div>
        </div>
    }
}

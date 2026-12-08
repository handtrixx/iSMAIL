//! Login view (classic username/password and/or OIDC), shown whenever the
//! session is missing or expired. Centered brand card on the sea; the
//! dashboard shell is not rendered until authenticated.

use crate::layout::Mark;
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
        <div class="loginwrap">
            <div class="panel login">
                <div class="body">
                    <div class="brand">
                        <Mark/>
                        <span class="name">"iSMAIL"</span>
                    </div>
                    <h3>"sign in"</h3>
                    {move || if a.classic_on.get() {
                        Either::Left(view! {
                            <div class="fields">
                                <div>
                                    <label>"username"</label>
                                    <input node_ref=u placeholder="username" prop:autocomplete="username"/>
                                </div>
                                <div>
                                    <label>"password"</label>
                                    <input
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
                                <button class="pri" on:click=move |_| do_login(a, &u, &p, msg)>"sign in"</button>
                            </div>
                        })
                    } else {
                        Either::Right(view! { <div/> })
                    }}
                    {move || if a.oidc_on.get() {
                        Either::Left(view! {
                            <p class="oidc"><a href="/api/oidc/start">"sign in with the identity provider"</a></p>
                        })
                    } else {
                        Either::Right(view! { <div/> })
                    }}
                    // neither form available: almost always a plain --serve without
                    // login flags (or a token-only server the browser can't use), so
                    // say so instead of leaving an empty card
                    {move || if !a.classic_on.get() && !a.oidc_on.get() {
                        Either::Left(view! {
                            <div class="notice info">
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
                    <p class="msg">{move || msg.get()}</p>
                </div>
            </div>
        </div>
    }
}

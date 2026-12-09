//! Tiny inline stroke icons (16 px, currentColor). The project carries no icon
//! font or framework sprite - these are the whole set, drawn to match the
//! night-trawl line weight.

use leptos::prelude::*;

#[component]
pub fn IconUser() -> impl IntoView {
    view! {
        <svg class="ic" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <circle cx="12" cy="8" r="4"/>
            <path d="M4 20c0-4 4-6 8-6s8 2 8 6"/>
        </svg>
    }
}

#[component]
pub fn IconLogout() -> impl IntoView {
    view! {
        <svg class="ic" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M9 4H5v16h4"/>
            <path d="M18 12H9"/>
            <path d="M14 8l4 4-4 4"/>
        </svg>
    }
}

#[component]
pub fn IconTheme() -> impl IntoView {
    view! {
        <svg class="ic" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <circle cx="12" cy="12" r="8"/>
            <path d="M12 4a8 8 0 0 1 0 16z" fill="currentColor" stroke="none"/>
        </svg>
    }
}

#[component]
pub fn IconPencil() -> impl IntoView {
    view! {
        <svg class="ic" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M4 20l4-1L20 7l-3-3L5 16l-1 4z"/>
        </svg>
    }
}

#[component]
pub fn IconTrash() -> impl IntoView {
    view! {
        <svg class="ic" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M4 7h16"/>
            <path d="M9 7V4h6v3"/>
            <path d="M6 7l1 13h10l1-13"/>
        </svg>
    }
}

#[component]
pub fn IconPause() -> impl IntoView {
    view! {
        <svg class="ic" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
            <path d="M9 5v14"/>
            <path d="M15 5v14"/>
        </svg>
    }
}

#[component]
pub fn IconPlay() -> impl IntoView {
    view! {
        <svg class="ic" viewBox="0 0 24 24" fill="currentColor" stroke="none" aria-hidden="true">
            <path d="M8 5l11 7-11 7z"/>
        </svg>
    }
}

#[component]
pub fn IconSort() -> impl IntoView {
    view! {
        <svg class="ic" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M8 9l4-4 4 4"/>
            <path d="M16 15l-4 4-4-4"/>
        </svg>
    }
}

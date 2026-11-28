//! What the account gate holds back, whether it closes on a sign-out, a withdrawn right or an expired offline
//! tolerance: the forwards end and the terminals detach on closing, the kept forwards come back on opening. The
//! snapshot and the channels follow it in `Snapshot`, the MCP socket in `LocalAgents`.

use gpui::{App, Global};

use crate::stores::account::AccountArea;
use crate::views::forwards::store::Forwards;
use crate::views::terminals::Terminals;

/// The gate as last seen, so only a change acts.
struct Seen(bool);

impl Global for Seen {}

pub fn init(cx: &mut App) {
    let open = AccountArea::open(cx);
    let area = AccountArea::get(cx);

    cx.set_global(Seen(open));
    cx.observe(&area, |_, cx| follow(cx)).detach();
}

fn follow(cx: &mut App) {
    let open = AccountArea::open(cx);

    if cx.global::<Seen>().0 == open {
        return;
    }

    cx.set_global(Seen(open));

    let forwards = Forwards::made(cx);

    if open {
        log::info!("gate: open, the kept forwards reopen");

        if let Some(forwards) = forwards {
            forwards.update(cx, |forwards, cx| forwards.resume(cx));
        }

        return;
    }

    log::info!("gate: closed, the forwards end and the terminals detach");

    if let Some(forwards) = forwards {
        forwards.update(cx, |forwards, cx| forwards.suspend(cx));
    }

    Terminals::get(cx).update(cx, |terminals, cx| terminals.detach_all(cx));
}

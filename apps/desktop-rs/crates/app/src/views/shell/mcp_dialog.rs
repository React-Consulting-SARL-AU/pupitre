use gpui::{AnyElement, App, IntoElement};
use ui::{ButtonVariant, ConfirmDialog};

use crate::i18n::t;
use crate::runtime::mcp;

/// Electron's `confirm` in `mcp.ts`: the change an AI agent of this computer waits on, refused unless allowed.
pub fn mcp_dialog(cx: &mut App) -> Option<AnyElement> {
    let pending = mcp::pending(cx)?;
    let words = &t(cx).mcp;
    let id = pending.id;

    Some(
        ConfirmDialog::new(
            format!("mcp-approval-{id}"),
            pending.request.title,
            pending.request.detail,
            words.allow,
            words.refuse,
            true,
        )
        .confirm_variant(ButtonVariant::Inverse)
        .on_confirm(move |_, cx| mcp::answer(id, true, cx))
        .on_cancel(move |_, cx| mcp::answer(id, false, cx))
        .into_any_element(),
    )
}

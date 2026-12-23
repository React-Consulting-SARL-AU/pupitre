use std::sync::Arc;
use std::time::SystemTime;

use contract::schema::FsStatResult;
use gpui::{
    AnyElement, App, Context, Image, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    SharedString, Styled, StyledImage, Window, div, img, prelude::FluentBuilder, relative,
};
use ui::scale::u;
use ui::tokens::RADIUS_MD;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, ConfirmDialog,
    EmptyState, ErrorNotice, Fact, FactList, IconButton, IconName, Markdown, RadioGroup,
    RadioOption, ScrollArea, Skeleton, StatusDot, StatusShape, Tone, TypeExt, WaitingLine,
};

use crate::format::{since, weight};
use crate::i18n::{fill, locale, t};
use crate::views::files::browser::FileBrowser;
use crate::views::files::paths::{Form, name_of, rendered_form};
use crate::views::files::store::{Preview, View, Write};

fn sheet(stat: &FsStatResult, cx: &App) -> impl IntoElement {
    let words = &t(cx).files;
    let modified = chrono::DateTime::parse_from_rfc3339(&stat.modified_at).map_or_else(
        |_| stat.modified_at.clone(),
        |moment| since(locale(cx), SystemTime::from(moment), SystemTime::now()),
    );

    FactList::new()
        .child(Fact::new(
            words.sheet_size,
            weight(locale(cx), stat.size_bytes),
        ))
        .child(Fact::new(
            words.sheet_type,
            stat.media_type
                .map_or(words.sheet_type_unknown, |media| media.as_str()),
        ))
        .child(Fact::new(words.sheet_modified, modified))
        .child(Fact::new(words.sheet_mode, stat.mode.clone()))
}

fn picture(image: Arc<Image>, cx: &App) -> impl IntoElement {
    div()
        .w_full()
        .max_h(u(480.))
        .rounded(u(RADIUS_MD))
        .bg(cx.theme().colors.sunken)
        .overflow_hidden()
        .child(
            img(image)
                .w_full()
                .max_h(u(480.))
                .object_fit(ObjectFit::Contain),
        )
}

fn markdown(text: SharedString, cx: &App) -> impl IntoElement {
    let colors = cx.theme().colors;

    div()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .rounded(u(RADIUS_MD))
        .border_1()
        .border_color(colors.line)
        .bg(colors.sunken)
        .debug_selector(|| "files-markdown".to_owned())
        .child(
            ScrollArea::new("files-markdown-scroll")
                .px_5()
                .py_4()
                .child(
                    Markdown::new("files-markdown-page", text).on_open(|url, _, cx| {
                        if url.starts_with("https://") {
                            cx.open_url(url);
                        }
                    }),
                ),
        )
}

fn header(browser: &FileBrowser, name: &str, cx: &mut Context<FileBrowser>) -> impl IntoElement {
    let words = &t(cx).files;
    let colors = cx.theme().colors;
    let held = browser.files.read(cx);
    let edited = held.draft.is_some();
    let form = matches!(&held.preview, Preview::Text { path, .. } if rendered_form(path).is_some());
    let view = held.view;
    let (switch, close) = (browser.files.clone(), browser.files.clone());

    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .truncate()
                        .font_data()
                        .text_control()
                        .text_color(colors.ink)
                        .child(name.to_owned()),
                )
                .when(edited, |title| {
                    title.child(
                        StatusDot::new(StatusShape::Filled, Tone::Neutral)
                            .size(8.)
                            .id("files-edited")
                            .label(words.preview_edited),
                    )
                }),
        )
        .when(form, |header| {
            let current = if view == View::Rendered {
                "rendered"
            } else {
                "source"
            };

            header.child(
                RadioGroup::segmented("files-view", words.view_label, current)
                    .option(RadioOption::new("rendered", words.view_rendered))
                    .option(RadioOption::new("source", words.view_source))
                    .on_change(move |value, _, cx| {
                        let view = if value.as_ref() == "rendered" {
                            View::Rendered
                        } else {
                            View::Source
                        };

                        switch.update(cx, |files, cx| files.set_view(view, cx));
                    }),
            )
        })
        .child(
            IconButton::new("files-close", IconName::X, words.preview_close)
                .variant(ButtonVariant::Discreet)
                .glyph(12.)
                .on_click(move |_, _, cx| close.update(cx, |files, cx| files.close(cx))),
        )
}

fn footer(browser: &FileBrowser, cx: &mut Context<FileBrowser>) -> impl IntoElement {
    let words = &t(cx).files;
    let colors = cx.theme().colors;
    let held = browser.files.read(cx);
    let edited = held.draft.is_some();
    let writing = matches!(held.write, Write::Writing);
    let written = match held.write {
        Write::Written { at } => Some(fill(
            words.save_done,
            &[("when", &since(locale(cx), at, SystemTime::now()))],
        )),
        _ => None,
    };
    let files = browser.files.clone();

    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .font_data()
                .text_caption()
                .text_color(colors.ink_3)
                .when_some(written, |status, written| {
                    status
                        .child(StatusDot::new(StatusShape::Filled, Tone::Ok).size(8.))
                        .child(written)
                }),
        )
        .child(
            Button::new("files-save", words.save)
                .icon(IconName::Save)
                .hint(words.save_title)
                .size(ButtonSize::Sm)
                .variant(if edited {
                    ButtonVariant::Inverse
                } else {
                    ButtonVariant::Default
                })
                .disabled(!edited)
                .loading(writing)
                .on_click(move |_, _, cx| files.update(cx, |files, cx| files.save(cx))),
        )
}

fn text_pane(
    browser: &mut FileBrowser,
    path: &str,
    stat: &FsStatResult,
    text: &SharedString,
    window: &mut Window,
    cx: &mut Context<FileBrowser>,
) -> AnyElement {
    let held = browser.files.read(cx);
    let drawn = rendered_form(path).filter(|_| held.view == View::Rendered);
    let shown = drawn.map(|_| {
        held.draft
            .clone()
            .map_or_else(|| text.clone(), SharedString::from)
    });
    let shown = shown.unwrap_or_default();

    let body = match drawn {
        Some(Form::Svg) => div()
            .flex()
            .flex_col()
            .gap_3()
            .child(picture(browser.drawing(shown), cx))
            .child(sheet(stat, cx))
            .into_any_element(),
        Some(Form::Markdown) => markdown(shown, cx).into_any_element(),
        None => match browser.editor_for(window, cx) {
            Some(editor) => editor.into_any_element(),
            None => div().into_any_element(),
        },
    };

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_3()
        .child(body)
        .child(footer(browser, cx))
        .into_any_element()
}

/// The file beside the folder: its text to edit, its image, or its card when the channel does not carry it.
pub fn preview(
    browser: &mut FileBrowser,
    window: &mut Window,
    cx: &mut Context<FileBrowser>,
) -> AnyElement {
    let words = &t(cx).files;
    let held = browser.files.read(cx);

    let Some(path) = held.preview.path().map(str::to_owned) else {
        browser.editor = None;

        return EmptyState::new(words.preview_empty)
            .icon(IconName::FileQuestion)
            .into_any_element();
    };

    let name = name_of(&path).to_owned();
    let leaving = held.leaving.is_some();
    let stale = match &held.write {
        Write::Stale(problem) => Some(problem.said(t(cx))),
        _ => None,
    };
    let failed = match &held.write {
        Write::Failed(problem) => Some(problem.said(t(cx))),
        _ => None,
    };
    let files = browser.files.clone();

    let leave = {
        let (confirm, stay) = (files.clone(), files.clone());

        ConfirmDialog::new(
            "files-leave",
            fill(words.leave_title, &[("name", &name)]),
            fill(words.leave_question, &[("name", &name)]),
            words.leave_discard,
            t(cx).common.cancel,
            leaving,
        )
        .on_confirm(move |_, cx| confirm.update(cx, |files, cx| files.confirm_leave(cx)))
        .on_cancel(move |_, cx| stay.update(cx, |files, cx| files.stay(cx)))
    };

    let stale = stale.map(|(message, fix)| {
        let files = files.clone();

        Callout::new(CalloutTone::Warn, message).fix(fix).action(
            Button::new("files-reread", words.stale_reread)
                .icon(IconName::RotateCw)
                .size(ButtonSize::Sm)
                .on_click(move |_, _, cx| files.update(cx, |files, cx| files.reread(cx))),
        )
    });

    let failed = failed.map(|(message, fix)| {
        let files = files.clone();

        ErrorNotice::new("files-save-failed", message)
            .fix(fix)
            .retry(words.save, move |_, cx| {
                files.update(cx, |files, cx| files.save(cx));
            })
    });

    let body = match &held.preview {
        Preview::Idle => div().into_any_element(),
        Preview::Reading { .. } => div()
            .flex()
            .flex_col()
            .gap_3()
            .child(WaitingLine::new(
                "files-preview-reading",
                words.preview_reading,
            ))
            .child(Skeleton::new("files-preview-skeleton", relative(1.), 160.))
            .into_any_element(),
        Preview::Failed { path, problem } => {
            let (message, fix) = problem.said(t(cx));
            let path = path.clone();

            ErrorNotice::new("files-preview-failed", message)
                .fix(fix)
                .retry(t(cx).common.retry, move |_, cx| {
                    files.update(cx, |files, cx| files.show(path.clone(), cx));
                })
                .into_any_element()
        }
        Preview::Image { image, stat, .. } => div()
            .flex()
            .flex_col()
            .gap_3()
            .child(picture(image.clone(), cx))
            .child(sheet(stat, cx))
            .into_any_element(),
        Preview::Unreadable { stat, problem, .. } => {
            let (message, fix) = match problem {
                Some(problem) => problem.said(t(cx)),
                None => (
                    words.unreadable_message.into(),
                    Some(words.unreadable_fix.into()),
                ),
            };
            let path = path.clone();

            div()
                .flex()
                .flex_col()
                .gap_4()
                .child(sheet(stat, cx))
                .child(
                    Callout::new(CalloutTone::Info, message).fix(fix).action(
                        Button::new("files-download", t(cx).transfers.download)
                            .icon(IconName::Download)
                            .hint(t(cx).transfers.download_title)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.download(path.clone(), false, cx);
                            })),
                    ),
                )
                .into_any_element()
        }
        Preview::Text {
            path, stat, text, ..
        } => {
            let (path, stat, text) = (path.clone(), stat.clone(), text.clone());

            text_pane(browser, &path, &stat, &text, window, cx)
        }
    };

    div()
        .flex()
        .flex_col()
        .size_full()
        .min_h_0()
        .gap_3()
        .line_height(relative(1.5))
        .debug_selector(|| "files-preview".to_owned())
        .child(header(browser, &name, cx))
        .child(leave)
        .children(stale)
        .children(failed)
        .child(body)
        .into_any_element()
}

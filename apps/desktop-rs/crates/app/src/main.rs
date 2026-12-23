mod args;
mod attention;
mod background;
mod boot;
mod demo;
#[cfg(all(test, unix))]
mod e2e;
mod fleet;
mod format;
mod i18n;
mod journal;
mod links;
mod looks;
mod memory;
mod order;
mod os;
mod runtime;
#[cfg(test)]
mod scale_lint_tests;
#[cfg(all(test, target_os = "macos"))]
mod screenshots;
mod stores;
#[cfg(test)]
mod testing;
mod views;
#[cfg(all(test, target_os = "macos"))]
mod zoom_shots;

use gpui::{App, AppContext, KeyBinding, Menu, MenuItem, actions};

use crate::args::USAGE;
use crate::os::{Arrivals, Started};
use crate::views::Gallery;

actions!(pupitre, [Quit, Hide]);

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();

    if let Some((server, state)) = demo::agent_arguments(&arguments) {
        std::process::exit(demo::serve(&server, &state));
    }

    env_logger::init();
    runtime::crash::install_crash_report();
    let _error_reports = runtime::error_reports::install();

    let env = |name: &str| std::env::var(name).ok();
    let args = match args::parse(&arguments, env) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("{error}\n\n{USAGE}");
            std::process::exit(2);
        }
    };

    if args.gallery {
        let locale = args.locale.unwrap_or_else(|| args::system_locale(env));

        run(None, move |cx| {
            i18n::set_locale(locale, cx);
            boot::open_window(cx, |window, cx| {
                ui::Theme::follow_system(window, cx);
                cx.new(|_| Gallery::new())
            });
        });
        return;
    }

    let plan = match boot::plan(&args, env) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!("{error}\n\n{USAGE}");
            std::process::exit(2);
        }
    };

    if let Some(folder) = plan.own_folder() {
        runtime::crash::report_into(folder.join("logs"));
    }

    let started = match plan.own_folder() {
        Some(folder) => match os::claim(folder, env) {
            Ok(Some(started)) => Some(started),
            Ok(None) => return,
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        },
        None => None,
    };

    let windowless = started.as_ref().is_some_and(Started::in_background);

    run(started, move |cx| boot::start(plan, windowless, cx));
}

/// A first launch shows the import before the runtime exists: what reads it waits, and closing that window quits.
fn once_wired(cx: &mut App, services: impl FnOnce(&mut App) + 'static) {
    if cx.has_global::<runtime::Runtime>() {
        services(cx);
        return;
    }

    let waiting = std::cell::Cell::new(Some(services));

    cx.observe_global::<runtime::Runtime>(move |cx| {
        if let Some(services) = waiting.take() {
            services(cx);
        }
    })
    .detach();
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() && !cx.has_global::<runtime::Runtime>() {
            cx.quit();
        }
    })
    .detach();
}

/// `started` is a run on our own folder: only then do the menus, links, instance lock and updates touch the system.
fn run(started: Option<Started>, ready: impl FnOnce(&mut App) + 'static) {
    let application = gpui_platform::application().with_assets(ui::Assets);
    let arrivals = started.as_ref().map(|_| Arrivals::new());

    if let (Some(arrivals), Some(started)) = (arrivals.as_ref(), started.as_ref()) {
        os::hook(&application, arrivals, &started.identity());
    }

    application.run(move |cx| {
        ui::init(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_action(|_: &Hide, cx| cx.defer(background::hide));
        views::shell::bind_keys(cx);
        terminal::view::bind_keys(cx);

        ready(cx);

        match (started, arrivals) {
            (Some(started), Some(arrivals)) => {
                cx.bind_keys([KeyBinding::new("cmd-q", Hide, None)]);
                once_wired(cx, move |cx| {
                    background::install(boot::reopen, cx);
                    background::hold_without_window(cx);
                    attention::install(&runtime::Runtime::identity(cx), cx);
                    os::start(started, arrivals, background::bring_back, cx);
                });
            }
            _ => {
                cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
                cx.on_window_closed(|cx, _| {
                    if cx.windows().is_empty() {
                        cx.quit();
                    }
                })
                .detach();
                cx.set_menus(vec![Menu {
                    name: "Pupitre".into(),
                    items: vec![MenuItem::action("Quit Pupitre", Quit)],
                    disabled: false,
                }]);
            }
        }

        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::TestAppContext;

    use super::once_wired;
    use crate::i18n::Locale;
    use crate::testing;

    #[gpui::test]
    fn what_reads_the_runtime_waits_for_it_behind_the_import(cx: &mut TestAppContext) {
        let ran = Rc::new(Cell::new(0));
        let counted = ran.clone();

        cx.update(|cx| once_wired(cx, move |_| counted.set(counted.get() + 1)));
        testing::settle(&cx.executor());

        assert_eq!(ran.get(), 0);

        cx.update(|cx| testing::app(Locale::En, cx));
        testing::settle(&cx.executor());

        assert_eq!(ran.get(), 1);

        let counted = ran.clone();

        cx.update(|cx| once_wired(cx, move |_| counted.set(counted.get() + 1)));

        assert_eq!(ran.get(), 2);
    }
}

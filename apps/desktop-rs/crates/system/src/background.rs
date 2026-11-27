/// Asks for a windowless start; the login item passes it on Windows, where no system call tells a login launch apart.
pub const BACKGROUND_ARGUMENT: &str = "--background";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    MacOs,
    Windows,
    Linux,
}

pub struct BackgroundNeeds {
    pub agents_listening: bool,
    pub kept_forwards: usize,
}

impl BackgroundNeeds {
    pub fn any(&self) -> bool {
        self.agents_listening || self.kept_forwards > 0
    }
}

pub struct BackgroundLaunch<'a> {
    pub platform: Platform,
    pub argv: &'a [String],
    pub opened_at_login: bool,
}

/// A launch that asks for the background with nothing to hold opens the window, as it always did.
pub fn starts_in_background(launch: &BackgroundLaunch, needs: &BackgroundNeeds) -> bool {
    let asked = launch.argv.iter().any(|arg| arg == BACKGROUND_ARGUMENT)
        || (launch.platform == Platform::MacOs && launch.opened_at_login);

    asked && needs.any()
}

pub struct TrayForward {
    pub id: String,
    pub label: String,
    pub local_port: u16,
    pub server: String,
    pub reconnecting: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TrayEntry {
    Open,
    Separator,
    AgentsListening,
    Forward {
        id: String,
        label: String,
        port: u16,
        server: String,
        down: bool,
    },
    Quit,
}

/// The tray menu as data: the app words each entry in the reader's language and wires `Open` and `Quit`.
pub fn tray_entries(agents_listening: bool, forwards: &[TrayForward]) -> Vec<TrayEntry> {
    let held: Vec<TrayEntry> = agents_listening
        .then_some(TrayEntry::AgentsListening)
        .into_iter()
        .chain(forwards.iter().map(|forward| TrayEntry::Forward {
            id: forward.id.clone(),
            label: forward.label.clone(),
            port: forward.local_port,
            server: forward.server.clone(),
            down: forward.reconnecting,
        }))
        .collect();

    let mut entries = vec![TrayEntry::Open, TrayEntry::Separator];

    if !held.is_empty() {
        entries.extend(held);
        entries.push(TrayEntry::Separator);
    }

    entries.push(TrayEntry::Quit);

    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(platform: Platform, argv: &[String], opened_at_login: bool) -> BackgroundLaunch<'_> {
        BackgroundLaunch {
            platform,
            argv,
            opened_at_login,
        }
    }

    fn needs(agents_listening: bool, kept_forwards: usize) -> BackgroundNeeds {
        BackgroundNeeds {
            agents_listening,
            kept_forwards,
        }
    }

    #[test]
    fn the_argument_or_a_mac_login_asks_for_the_background() {
        let flagged = vec![BACKGROUND_ARGUMENT.to_owned()];

        assert!(starts_in_background(
            &launch(Platform::Windows, &flagged, false),
            &needs(true, 0)
        ));
        assert!(starts_in_background(
            &launch(Platform::MacOs, &[], true),
            &needs(false, 2)
        ));
        assert!(!starts_in_background(
            &launch(Platform::Linux, &[], true),
            &needs(true, 2)
        ));
        assert!(!starts_in_background(
            &launch(Platform::MacOs, &[], false),
            &needs(true, 2)
        ));
    }

    #[test]
    fn nothing_to_hold_opens_the_window() {
        let flagged = vec![BACKGROUND_ARGUMENT.to_owned()];

        assert!(!starts_in_background(
            &launch(Platform::Windows, &flagged, false),
            &needs(false, 0)
        ));
    }

    #[test]
    fn an_idle_tray_offers_open_and_quit() {
        assert_eq!(
            tray_entries(false, &[]),
            [TrayEntry::Open, TrayEntry::Separator, TrayEntry::Quit]
        );
    }

    #[test]
    fn the_tray_lists_what_the_background_holds() {
        let forward = TrayForward {
            id: "f1".into(),
            label: "postgres".into(),
            local_port: 5432,
            server: "mclovin".into(),
            reconnecting: true,
        };

        assert_eq!(
            tray_entries(true, &[forward]),
            [
                TrayEntry::Open,
                TrayEntry::Separator,
                TrayEntry::AgentsListening,
                TrayEntry::Forward {
                    id: "f1".into(),
                    label: "postgres".into(),
                    port: 5432,
                    server: "mclovin".into(),
                    down: true,
                },
                TrayEntry::Separator,
                TrayEntry::Quit,
            ]
        );
    }
}

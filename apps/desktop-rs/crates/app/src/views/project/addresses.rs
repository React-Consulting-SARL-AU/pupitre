use contract::{Project, ProjectState};

/// One port of one process, as the overview lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddressLine {
    pub label: String,
    pub process: String,
    pub host: String,
    pub port: u16,
    pub live: bool,
    pub hostname: Option<String>,
    /// None without an access gate on the agent.
    pub guarded: Option<bool>,
}

impl AddressLine {
    pub fn url(&self) -> Option<String> {
        self.hostname
            .as_ref()
            .map(|hostname| format!("https://{hostname}"))
    }

    /// What the line shows and copies: the published name, or the address the machine sees.
    pub fn shown(&self) -> String {
        match &self.hostname {
            Some(hostname) => hostname.clone(),
            None => format!("{}:{}", self.host, self.port),
        }
    }

    /// Only an `https://` address that answers is opened from this computer.
    pub fn openable(&self) -> bool {
        self.hostname.is_some() && self.live
    }
}

pub fn route_label(process_count: usize, process: &str, label: &str) -> String {
    if process_count > 1 {
        format!("{process}/{label}")
    } else {
        label.to_owned()
    }
}

pub fn address_lines(project: &Project, main_label: &str) -> Vec<AddressLine> {
    let count = project.processes.len();

    project
        .processes
        .iter()
        .flat_map(|process| {
            let live = ProjectState::from(process.state).is_running();
            let guarded = project.guarded(process);
            let routes: Vec<(String, u16, Option<String>)> = if process.routes.is_empty() {
                vec![(main_label.to_owned(), process.port, None)]
            } else {
                process
                    .routes
                    .iter()
                    .map(|route| (route.label.clone(), route.port, route.hostname.clone()))
                    .collect()
            };

            routes
                .into_iter()
                .map(move |(label, port, hostname)| AddressLine {
                    label: route_label(count, &process.id, &label),
                    process: process.id.clone(),
                    host: process.host.clone(),
                    port,
                    live,
                    hostname,
                    guarded,
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(json: &str) -> Project {
        serde_json::from_str(json).unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn a_process_without_routes_shows_its_main_port() {
        let lines = address_lines(
            &project(
                r#"{"name":"api","dir":"api","path":"/p/api","state":"stopped","processes":[{"id":"api","pkgmgr":"bun","host":"127.0.0.1","port":3000,"cmd":"bun dev","dir":".","path":"/p/api","routes":[],"state":"stopped"}]}"#,
            ),
            "main",
        );

        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].label, "main");
        assert_eq!(lines[0].shown(), "127.0.0.1:3000");
        assert!(!lines[0].openable());
        assert_eq!(lines[0].guarded, None);
    }

    #[test]
    fn several_processes_name_their_routes_by_process() {
        let lines = address_lines(
            &project(
                r#"{"name":"intranet","dir":"intranet","path":"/p/i","state":"online","protected":true,"processes":[
                {"id":"server","pkgmgr":"gradle","host":"127.0.0.1","port":8081,"cmd":"./gradlew bootRun","dir":".","path":"/p/i","routes":[{"label":"api","port":8081,"hostname":"api.example.dev"}],"state":"online"},
                {"id":"client","pkgmgr":"pnpm","host":"127.0.0.1","port":3001,"cmd":"pnpm dev","dir":"client","path":"/p/i/client","routes":[{"label":"web","port":3001}],"state":"online","protected":false}]}"#,
            ),
            "main",
        );

        assert_eq!(lines[0].label, "server/api");
        assert_eq!(lines[0].url().as_deref(), Some("https://api.example.dev"));
        assert!(lines[0].openable());
        assert_eq!(lines[0].guarded, Some(true));
        assert_eq!(lines[1].label, "client/web");
        assert_eq!(lines[1].guarded, Some(false));
    }
}

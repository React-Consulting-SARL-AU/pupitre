use std::collections::BTreeMap;

use gocompat::sprintf;

use super::{DOWNLOADED, FakeState, Firewall, JOINED, MISE_VERSION, UNKNOWN_SIGNER, UnitState, after, digest, errno, fail, printed};
use crate::real::path::{base, dir};
use crate::{Command, Error, ExitError, Output, Result};

impl FakeState {
    /// Like the real one, a dump program writes its archive to the path it was given, or prints it when given none.
    pub(super) fn dump(&mut self, args: &[String]) -> Output {
        for arg in args {
            for flag in ["--file=", "--result-file=", "--archive="] {
                if let Some(path) = arg.strip_prefix(flag) {
                    self.files.insert(path.to_string(), b"dump".to_vec());
                    self.mutate(format!("write {path}"));

                    return Output::default();
                }
            }
        }

        printed("dump")
    }

    /// Like sshd -T: the first setting wins except Port and ListenAddress, which add up; no Include skips sshd_config.d.
    pub(super) fn sshd(&self, args: &[String]) -> Output {
        const MAIN: &str = "/etc/ssh/sshd_config";

        if !args.iter().any(|arg| arg == "-T") {
            return Output::default();
        }

        let main = self.files.get(MAIN);
        let mut sources: Vec<&String> = Vec::new();

        if main.is_none_or(|content| String::from_utf8_lossy(content).contains("Include")) {
            sources.extend(self.files.keys().filter(|path| path.starts_with("/etc/ssh/sshd_config.d/")));
        }

        let main_path = MAIN.to_string();
        if main.is_some() {
            sources.push(&main_path);
        }

        let mut effective: BTreeMap<String, Vec<String>> = BTreeMap::new();

        for source in sources {
            let content = String::from_utf8_lossy(&self.files[source]).into_owned();

            for line in content.split('\n') {
                let Some((key, value)) = line.trim().split_once(' ') else {
                    continue;
                };

                let key = key.to_lowercase();
                if key == "include" {
                    continue;
                }

                let values = value.split_whitespace().map(str::to_string);

                if key == "port" || key == "listenaddress" {
                    effective.entry(key).or_default().extend(values);

                    continue;
                }

                effective.entry(key).or_insert_with(|| values.collect());
            }
        }

        for (key, value) in [("permitrootlogin", "prohibit-password"), ("passwordauthentication", "yes"), ("port", "22")] {
            effective.entry(key.to_string()).or_insert_with(|| vec![value.to_string()]);
        }

        let mut out = String::new();

        for (key, values) in &effective {
            for value in values {
                // A real sshd -T prints prohibit-password under its older name.
                let rendered = if key == "permitrootlogin" && value == "prohibit-password" { "without-password" } else { value };
                out.push_str(&format!("{key} {rendered}\n"));
            }
        }

        printed(&out)
    }

    pub(super) fn claude_install(&mut self, owner: &str) -> Result<Output> {
        let home = self.users.get(owner).filter(|home| !home.is_empty()).cloned().unwrap_or_else(|| format!("/home/{owner}"));
        let path = format!("{home}/.local/bin/claude");

        if let Err(err) = self.write_file(&path, b"claude", 0o755) {
            return fail("claude", &err.to_string());
        }

        self.owners.insert(path, format!("{owner}:{owner}"));

        Ok(printed("Claude Code installed\n"))
    }

    /// A download to -o leaves a file behind, or a fetch step could never be skipped on a replay.
    pub(super) fn curl(&mut self, args: &[String]) -> Result<Output> {
        let url = args.last().cloned().unwrap_or_default();

        for index in 0..args.len().saturating_sub(1) {
            if args[index] != "-o" && args[index] != "--output" {
                continue;
            }

            let target = args[index + 1].clone();
            self.fetched.insert(target.clone(), url);

            let body = self.downloaded();

            return self.write_file(&target, body.as_bytes(), 0o755).map(|()| Output::default());
        }

        if let Some(body) = self.published(&url) {
            return Ok(printed(&body));
        }

        Ok(printed(self.replies.get("curl").map(String::as_str).unwrap_or_default()))
    }

    fn downloaded(&self) -> String {
        match self.replies.get("curl") {
            Some(body) if !body.is_empty() => body.clone(),
            _ => DOWNLOADED.to_string(),
        }
    }

    /// Checksums are honest by default; an answer keyed on the same URL wins, which is how a test publishes a wrong one.
    fn published(&self, url: &str) -> Option<String> {
        let name = base(url);

        if let Some(file) = name.strip_suffix(".sha256") {
            return Some(format!("{}  {file}\n", digest(self.downloaded())));
        }

        if url.ends_with("mise.jdx.dev/VERSION") {
            return Some(format!("{MISE_VERSION}\n"));
        }

        if name == "SHASUMS256.txt" {
            let folder = base(&dir(url));
            let version = folder.strip_prefix('v').unwrap_or(&folder);
            let digest = digest(self.downloaded());

            return Some(format!("{digest}  ./mise-v{version}-linux-x64\n{digest}  ./mise-v{version}-linux-arm64\n"));
        }

        None
    }

    /// A mismatch is staged by publishing a wrong digest, never by lying about the file.
    pub(super) fn sha256sum(&self, args: &[String]) -> Result<Output> {
        let target = args.last().map(String::as_str).unwrap_or_default();

        match self.read_file(target) {
            Ok(content) => Ok(printed(&format!("{}  {target}\n", digest(content)))),
            Err(_) => fail("sha256sum", &format!("sha256sum: {target}: No such file or directory")),
        }
    }

    /// The file stays even when a later step fails, as with the real one on a file system that refuses it.
    pub(super) fn fallocate(&mut self, args: &[String]) -> Result<Output> {
        let Some(path) = args.last() else {
            return fail("fallocate", "fallocate: no filename specified");
        };

        self.write_file(path, &[], 0o644).map(|()| Output::default())
    }

    /// Leaves the folder and archives entries behind, or an unpack step could never be skipped on a replay.
    pub(super) fn tar(&mut self, cmd: &Command) -> Result<Output> {
        let args = &cmd.argv[1..];
        let mut archive = String::new();
        let mut dest = String::new();

        for (index, arg) in args.iter().enumerate() {
            if arg == "-C" || arg == "--directory" {
                dest = after(args, index).to_string();
            } else if arg == "-f" || arg == "--file" || (arg.starts_with('-') && !arg.starts_with("--") && arg.ends_with('f')) {
                archive = after(args, index).to_string();
            }
        }

        if archive == "-" {
            archive = cmd.stdin_path.clone();
        }

        if self.read_file(&archive).is_err() {
            return fail("tar", &format!("tar: {archive}: Cannot open: No such file or directory"));
        }

        if dest.is_empty() {
            return fail("tar", "tar: refusing to extract without a destination");
        }

        if let Err(err) = self.mkdir_all(&dest, 0o755) {
            return fail("tar", &err.to_string());
        }

        for entry in self.archives.get(&archive).cloned().unwrap_or_default() {
            let made = format!("{dest}/{entry}");

            if let Err(err) = self.write_file(&made, format!("extrait de {archive}").as_bytes(), 0o755) {
                return fail("tar", &err.to_string());
            }

            if cmd.user.is_empty() || cmd.user == "root" {
                continue;
            }

            let mut at = made;
            while at != dest && at.starts_with(&format!("{dest}/")) {
                let parent = dir(&at);
                self.owners.insert(at, format!("{0}:{0}", cmd.user));
                at = parent;
            }
        }

        Ok(Output::default())
    }

    /// Lays down the entries a test declared for the archive, under -d.
    pub(super) fn unzip(&mut self, args: &[String]) -> Result<Output> {
        let mut archive = String::new();
        let mut dest = String::new();

        for (index, arg) in args.iter().enumerate() {
            if arg == "-d" {
                dest = after(args, index).to_string();
            } else if !arg.starts_with('-') && archive.is_empty() && (index == 0 || args[index - 1] != "-d") {
                archive = arg.clone();
            }
        }

        if self.read_file(&archive).is_err() || dest.is_empty() {
            return fail("unzip", &format!("unzip: cannot find or open {archive}"));
        }

        for entry in self.archives.get(&archive).cloned().unwrap_or_default() {
            if let Err(err) = self.write_file(&format!("{dest}/{entry}"), format!("extrait de {archive}").as_bytes(), 0o755) {
                return fail("unzip", &err.to_string());
            }
        }

        Ok(Output::default())
    }

    pub(super) fn gunzip(&mut self, args: &[String]) -> Result<Output> {
        let path = args.last().cloned().unwrap_or_default();

        let Ok(content) = self.read_file(&path) else {
            return fail("gunzip", &format!("gunzip: {path}: No such file or directory"));
        };

        if let Err(err) = self.write_file(path.strip_suffix(".gz").unwrap_or(&path), &content, 0o644) {
            return fail("gunzip", &err.to_string());
        }

        self.remove(&path).map(|()| Output::default())
    }

    pub(super) fn chmod(&mut self, args: &[String]) -> Result<Output> {
        if args.len() < 2 {
            return fail("chmod", "chmod: missing operand");
        }

        let digits = &args[0];
        let mode = match u32::from_str_radix(digits, 8) {
            Ok(mode) if !digits.starts_with('+') => mode,
            _ => return fail("chmod", &format!("chmod: invalid mode: '{digits}'")),
        };

        for path in &args[1..] {
            self.modes.insert(path.clone(), mode);
        }

        Ok(Output::default())
    }

    pub(super) fn rm(&mut self, args: &[String]) -> Output {
        for path in args.iter().filter(|arg| !arg.starts_with('-')) {
            let under = format!("{path}/");
            let files: Vec<String> = self.files.keys().filter(|known| *known == path || known.starts_with(&under)).cloned().collect();

            for known in files {
                let _ = self.remove(&known);
            }

            let dirs: Vec<String> = self.dirs.iter().filter(|known| *known == path || known.starts_with(&under)).cloned().collect();

            for known in dirs {
                self.dirs.remove(&known);
                self.mutate(format!("remove {known}"));
            }

            self.links.remove(path);
        }

        Output::default()
    }

    /// Keeps the extensions it was given, so a second install of the same list has nothing left to do.
    pub(super) fn code_server(&mut self, args: &[String]) -> Output {
        for (index, arg) in args.iter().enumerate() {
            match arg.as_str() {
                "--list-extensions" => {
                    let names: Vec<&str> = self.extensions.keys().map(String::as_str).collect();

                    return printed(&format!("{}\n", names.join("\n")));
                }
                "--install-extension" => {
                    let name = after(args, index).to_string();
                    self.extensions.insert(name.clone(), "1.0.0".to_string());
                    self.mutate(format!("code --install-extension {name}"));
                }
                "--uninstall-extension" => {
                    let name = after(args, index).to_string();
                    self.extensions.remove(&name);
                    self.mutate(format!("code --uninstall-extension {name}"));
                }
                _ => {}
            }
        }

        Output::default()
    }

    /// A symlink holds its target, which readlink reads back and which lets a replay skip the linking step.
    pub(super) fn ln(&mut self, args: &[String]) -> Result<Output> {
        let words: Vec<&String> = args.iter().filter(|arg| !arg.starts_with('-')).collect();

        if words.len() < 2 {
            return fail("ln", "ln: missing file operand");
        }

        let (source, link) = (words[0].clone(), words[1].clone());

        if !symbolic(args) {
            let Ok(content) = self.read_file(&source) else {
                return fail("ln", &format!("ln: failed to access '{source}': No such file or directory"));
            };

            self.files.insert(link.clone(), content);
            self.mutate(format!("ln {link} = {source}"));

            return Ok(Output::default());
        }

        self.links.insert(link.clone(), source.clone());
        self.mutate(format!("ln {link} -> {source}"));

        Ok(Output::default())
    }

    /// Like gzip -d: the archive goes unless --keep, and --stdout prints what standard input holds.
    pub(super) fn gzip(&mut self, cmd: &Command) -> Result<Output> {
        let args = &cmd.argv[1..];
        let has = |flag: &str| args.iter().any(|arg| arg == flag);
        let path = args.last().cloned().unwrap_or_default();

        if !has("--decompress") && !has("-d") {
            return fail("gzip", "gzip: compression is not played by the fake");
        }

        if has("--stdout") || has("-c") {
            let content = self.stdin(cmd)?;

            return Ok(printed(&String::from_utf8_lossy(&content)));
        }

        let Ok(content) = self.read_file(&path) else {
            return fail("gzip", &format!("gzip: {path}: No such file or directory"));
        };

        if let Err(err) = self.write_file(path.strip_suffix(".gz").unwrap_or(&path), &content, 0o644) {
            return fail("gzip", &err.to_string());
        }

        if has("--keep") || has("-k") {
            return Ok(Output::default());
        }

        self.remove(&path).map(|()| Output::default())
    }

    /// Refused when a link stands on the path, as root refuses a link another account planted.
    fn stdin(&self, cmd: &Command) -> Result<Vec<u8>> {
        let mut at = cmd.stdin_path.clone();

        while at != "/" && at != "." {
            if self.links.contains_key(&at) {
                return Err(errno("open", &cmd.stdin_path, libc::ELOOP));
            }

            at = dir(&at);
        }

        self.read_file(&cmd.stdin_path)
    }

    /// The fake keeps the running kernel's settings under /proc/sys.
    pub(super) fn sysctl(&mut self, args: &[String]) -> Result<Output> {
        if !args.iter().any(|arg| arg == "-p") {
            return Ok(Output::default());
        }

        let path = args.last().cloned().unwrap_or_default();

        let Ok(content) = self.read_file(&path) else {
            return fail("sysctl", &format!("sysctl: cannot open \"{path}\": No such file or directory"));
        };

        for line in String::from_utf8_lossy(&content).split('\n') {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };

            let key = key.trim();
            if key.is_empty() || key.starts_with('#') {
                continue;
            }

            self.files.insert(format!("/proc/sys/{}", key.replace('.', "/")), format!("{}\n", value.trim()).into_bytes());
        }

        Ok(Output::default())
    }

    pub(super) fn readlink(&self, args: &[String]) -> Result<Output> {
        let path = args.last().map(String::as_str).unwrap_or_default();

        match self.links.get(path) {
            Some(target) => Ok(printed(&format!("{target}\n"))),
            None => fail("readlink", ""),
        }
    }

    /// The keyring file --dearmor writes is what makes the repository step skippable once there.
    pub(super) fn gpg(&mut self, args: &[String]) -> Result<Output> {
        if args.iter().any(|arg| arg == "--show-keys") {
            return self.show_keys(args.last().map(String::as_str).unwrap_or_default());
        }

        let mut out = String::new();
        let mut input = String::new();

        for (index, arg) in args.iter().enumerate() {
            if arg == "-o" || arg == "--output" {
                out = after(args, index).to_string();
            } else if !arg.starts_with('-') && (index == 0 || (args[index - 1] != "-o" && args[index - 1] != "--output")) {
                input = arg.clone();
            }
        }

        if out.is_empty() {
            return fail("gpg", "gpg: no output file");
        }

        let Ok(content) = self.read_file(&input) else {
            return fail("gpg", &format!("gpg: can't open '{input}'"));
        };

        self.write_file(&out, &content, 0o644).map(|()| Output::default())
    }

    /// Each key comes with a subkey whose fingerprint is not the key's.
    fn show_keys(&self, path: &str) -> Result<Output> {
        if self.read_file(path).is_err() {
            return fail("gpg", &format!("gpg: can't open '{path}'"));
        }

        let url = self.fetched.get(path).map(String::as_str).unwrap_or_default();

        let mut signers: Vec<String> = match self.signers.get(url) {
            Some(served) => served.clone(),
            None => crate::apt::pinned(url).iter().map(|fingerprint| fingerprint.to_string()).collect(),
        };

        if signers.is_empty() {
            signers = vec![UNKNOWN_SIGNER.to_string()];
        }

        let mut out = String::new();

        for fingerprint in &signers {
            out.push_str(&format!("pub:-:4096:1:{}:1487788586:::-:::scESA::::::23::0:\n", fingerprint.get(24..).unwrap_or_default()));
            out.push_str(&format!("fpr:::::::::{fingerprint}:\n"));
            out.push_str("uid:-::::1487792064::0::Vendor Packaging <packaging@example.org>::::::::::0:\n");
            out.push_str("sub:-:4096:1:7EA0A9C3F273FCD8:1487788586::::::s::::::23:\n");
            out.push_str(&format!("fpr:::::::::{}7EA0A9C3F273FCD8:\n", "A".repeat(24)));
        }

        Ok(printed(&out))
    }

    /// An answer wins over this; up and set keep the hostname and SSH flags that debug prefs reads back.
    pub(super) fn tailscale(&mut self, args: &[String]) -> Output {
        match args.first().map(String::as_str) {
            Some("up") => {
                self.tailnet = true;
                self.keep_prefs(args);
                self.mutate("tailscale up");
            }
            Some("set") => {
                self.keep_prefs(args);
                self.mutate(format!("tailscale set {}", args[1..].join(" ")));
            }
            Some("logout") => {
                self.tailnet = false;
                self.mutate("tailscale logout");
            }
            Some("status") if self.tailnet => return printed(&format!("{JOINED}\n")),
            Some("status") => return printed("{\"BackendState\":\"NeedsLogin\"}\n"),
            Some("debug") if after(args, 0) == "prefs" => {
                return printed(&sprintf!("{\"Hostname\":%q,\"RunSSH\":%t}\n", self.prefs.hostname.as_str(), self.prefs.ssh));
            }
            _ => {}
        }

        Output::default()
    }

    fn keep_prefs(&mut self, args: &[String]) {
        for arg in &args[1..] {
            if let Some(hostname) = arg.strip_prefix("--hostname=") {
                self.prefs.hostname = hostname.to_string();
            } else if arg == "--ssh" || arg == "--ssh=true" {
                self.prefs.ssh = true;
            } else if arg == "--ssh=false" {
                self.prefs.ssh = false;
            }
        }
    }

    /// Writes the requested image, so a capture is a file that can then be listed.
    pub(super) fn chrome(&mut self, args: &[String]) -> Result<Output> {
        for arg in args {
            if let Some(target) = arg.strip_prefix("--screenshot=") {
                let body = match self.replies.get("screenshot") {
                    Some(body) if !body.is_empty() => body.clone().into_bytes(),
                    _ => b"\x89PNG\r\n".to_vec(),
                };

                return self.write_file(target, &body, 0o644).map(|()| Output::default());
            }
        }

        Ok(Output::default())
    }

    pub(super) fn dpkg_query(&self, args: &[String]) -> Result<Output> {
        let pkg = args.last().map(String::as_str).unwrap_or_default();

        let Some(version) = self.packages.get(pkg) else {
            return fail("dpkg-query", &format!("dpkg-query: no packages found matching {pkg}"));
        };

        if args.iter().any(|arg| arg.contains("Version")) {
            return Ok(printed(&format!("{version}\n")));
        }

        Ok(printed("install ok installed"))
    }

    pub(super) fn apt_get(&mut self, args: &[String]) -> Result<Output> {
        let (action, packages, only_upgrade) = parse_apt(args);

        match action.as_str() {
            "update" => {
                self.updates += 1;
                self.mutate("apt-get update");
            }
            "install" => {
                for pkg in packages {
                    if let Some(stderr) = self.failures.get(&format!("apt:{pkg}")) {
                        return fail("apt-get", &stderr.clone());
                    }

                    if only_upgrade {
                        if let Some(next) = self.upgrades.remove(&pkg) {
                            self.packages.insert(pkg.clone(), next);
                            self.mutate(format!("apt-get upgrade {pkg}"));
                        }

                        continue;
                    }

                    // A virtual name lands its provider, as apt does: Ubuntu's chromium is a snap stub named chromium-browser.
                    let pkg = self.provides.get(&pkg).cloned().unwrap_or(pkg);

                    // apt-get install takes an installed package to its candidate.
                    if !self.packages.contains_key(&pkg) {
                        self.packages.insert(pkg.clone(), "1.0".to_string());
                    } else if let Some(next) = self.upgrades.remove(&pkg) {
                        self.packages.insert(pkg.clone(), next);
                    }

                    self.mutate(format!("apt-get install {pkg}"));
                }
            }
            "remove" => {
                for pkg in packages {
                    self.packages.remove(&pkg);
                    self.mutate(format!("apt-get remove {pkg}"));
                }
            }
            _ => return fail("apt-get", &format!("E: Invalid operation {action}")),
        }

        Ok(Output::default())
    }

    pub(super) fn systemctl(&mut self, args: &[String]) -> Result<Output> {
        let mut action = String::new();
        let mut unit = String::new();

        for arg in args.iter().filter(|arg| !arg.starts_with('-')) {
            if action.is_empty() {
                action = arg.clone();
            } else {
                unit = arg.clone();
            }
        }

        let state = self.units.get(&unit).copied().unwrap_or_default();

        match action.as_str() {
            "show" if args.iter().any(|arg| arg == "InvocationID") => {
                if state == UnitState::Absent {
                    return Ok(printed("\n"));
                }

                return Ok(printed(&format!("run-{unit}\n")));
            }
            "show" if state == UnitState::Absent => return Ok(printed("not-found\n")),
            "show" => return Ok(printed("loaded\n")),
            "daemon-reload" | "reboot" => self.mutate(format!("systemctl {action}")),
            "enable" | "start" => {
                self.units.insert(unit.clone(), UnitState::Active);
                self.mutate(format!("systemctl {action} {unit}"));
            }
            "disable" | "stop" => {
                if state != UnitState::Absent {
                    self.units.insert(unit.clone(), UnitState::Inactive);
                }

                self.mutate(format!("systemctl {action} {unit}"));
            }
            "restart" | "reload" => {
                if state == UnitState::Absent {
                    return fail("systemctl", &format!("Failed to {action} {unit}.service: Unit {unit}.service not found."));
                }

                *self.restarts.entry(unit.clone()).or_default() += 1;
                self.units.insert(unit.clone(), UnitState::Active);
                self.mutate(format!("systemctl {action} {unit}"));
            }
            "is-active" if state == UnitState::Active => return Ok(printed("active\n")),
            "is-active" => {
                let shown = if state == UnitState::Absent { UnitState::Inactive } else { state };

                return Err(Error::Exit {
                    exit: ExitError { program: "systemctl".to_string(), code: 3, stderr: String::new() },
                    output: Output { stdout: format!("{}\n", shown.as_str()), stderr: String::new(), code: 3 },
                });
            }
            _ => return fail("systemctl", &format!("Unknown command verb {action}.")),
        }

        Ok(Output::default())
    }

    pub(super) fn id(&self, args: &[String]) -> Result<Output> {
        let name = args.last().map(String::as_str).unwrap_or_default();

        if !self.users.contains_key(name) {
            return fail("id", &format!("id: '{name}': no such user"));
        }

        let mut words = vec![name.to_string()];
        words.extend(self.groups.get(name).cloned().unwrap_or_default());

        Ok(printed(&format!("{}\n", words.join(" "))))
    }

    /// Only usermod -aG <group> <user>: the form the modules use, and the one that makes joining a group replayable.
    pub(super) fn usermod(&mut self, args: &[String]) -> Result<Output> {
        let name = args.last().cloned().unwrap_or_default();

        if !self.users.contains_key(&name) {
            return fail("usermod", &format!("usermod: user '{name}' does not exist"));
        }

        for (index, arg) in args.iter().enumerate() {
            if arg != "-aG" && arg != "-G" {
                continue;
            }

            let listed = after(args, index);
            let held = self.groups.entry(name.clone()).or_default();

            for group in listed.split(',') {
                if !held.iter().any(|existing| existing == group) {
                    held.push(group.to_string());
                }
            }

            self.mutate(format!("usermod {name} {listed}"));
        }

        Ok(Output::default())
    }

    pub(super) fn useradd(&mut self, args: &[String]) -> Result<Output> {
        let name = args.last().cloned().unwrap_or_default();

        if self.users.contains_key(&name) {
            return fail("useradd", &format!("useradd: user '{name}' already exists"));
        }

        let home = format!("/home/{name}");
        self.users.insert(name.clone(), home.clone());

        // An existing home keeps its owner, as useradd warns.
        if !self.known(&home) {
            self.owners.insert(home.clone(), format!("{name}:{name}"));
        }

        self.dirs.insert(home);
        self.mutate(format!("useradd {name}"));

        Ok(Output::default())
    }

    pub(super) fn ufw(&mut self, args: &[String]) -> Result<Output> {
        let words: Vec<&str> = args.iter().map(String::as_str).filter(|arg| !arg.starts_with('-')).collect();
        let word = |index: usize| words.get(index).copied().unwrap_or_default();

        match word(0) {
            "" => return fail("ufw", "ERROR: not enough args"),
            "status" => return Ok(printed(&self.firewall.status())),
            "show" => return Ok(printed(&self.firewall.added())),
            "default" => {
                if word(2) == "incoming" {
                    self.firewall.incoming = word(1).to_string();
                } else {
                    self.firewall.outgoing = word(1).to_string();
                }

                self.mutate(format!("ufw default {} {}", word(1), word(2)));
            }
            "allow" => {
                let rule = rule_of(&words[1..]);
                if self.firewall.rules.contains(&rule) {
                    return Ok(printed("Skipping adding existing rule\n"));
                }

                self.firewall.rules.push(rule.clone());

                if let Some(comment) = comment_of(&words) {
                    self.firewall.comments.insert(rule.clone(), comment.to_string());
                }

                self.mutate(format!("ufw allow {rule}"));
            }
            "delete" => {
                let rule = rule_of(words.get(2..).unwrap_or_default());
                self.firewall.rules.retain(|existing| *existing != rule);
                self.mutate(format!("ufw delete allow {rule}"));
            }
            "enable" => {
                self.firewall.active = true;
                self.mutate("ufw enable");
            }
            "disable" => {
                self.firewall.active = false;
                self.mutate("ufw disable");
            }
            _ => return fail("ufw", "ERROR: Invalid syntax"),
        }

        Ok(Output::default())
    }
}

fn symbolic(args: &[String]) -> bool {
    args.iter().any(|arg| (arg.starts_with('-') && !arg.starts_with("--") && arg.contains('s')) || arg == "--symbolic")
}

fn parse_apt(args: &[String]) -> (String, Vec<String>, bool) {
    let mut action = String::new();
    let mut packages = Vec::new();
    let mut only_upgrade = false;
    let mut words = args.iter();

    while let Some(arg) = words.next() {
        if arg == "-o" {
            words.next();
        } else if arg == "--only-upgrade" {
            only_upgrade = true;
        } else if arg.starts_with('-') {
            continue;
        } else if action.is_empty() {
            action = arg.clone();
        } else {
            packages.push(arg.clone());
        }
    }

    (action, packages, only_upgrade)
}

fn comment_of<'a>(words: &[&'a str]) -> Option<&'a str> {
    words.iter().position(|word| *word == "comment").and_then(|at| words.get(at + 1)).copied()
}

/// An interface rule (allow in on tailscale0) prints as ufw does: "Anywhere on tailscale0".
fn rule_of(words: &[&str]) -> String {
    if words.len() >= 3 && words[0] == "in" && words[1] == "on" {
        return format!("Anywhere on {}", words[2]);
    }

    words.first().copied().unwrap_or_default().to_string()
}

impl Firewall {
    fn status(&self) -> String {
        if !self.active {
            return "Status: inactive\n".to_string();
        }

        let mut out = format!(
            "Status: active\nLogging: on (low)\nDefault: {} (incoming), {} (outgoing), disabled (routed)\nNew profiles: skip\n\nTo                         Action      From\n--                         ------      ----\n",
            self.incoming, self.outgoing
        );

        for rule in &self.rules {
            out.push_str(&format!("{rule:<26} ALLOW IN    Anywhere\n"));
        }

        for rule in &self.rules {
            out.push_str(&format!("{:<26} ALLOW IN    Anywhere (v6)\n", format!("{rule} (v6)")));
        }

        out
    }

    /// Listed whether the firewall is up or not, as ufw show added does.
    fn added(&self) -> String {
        let mut out = String::from("Added user rules (see 'ufw status' for running firewall):\n");

        for rule in &self.rules {
            let mut given = match rule.strip_prefix("Anywhere on ") {
                Some(interface) => format!("in on {interface}"),
                None => rule.clone(),
            };

            if let Some(comment) = self.comments.get(rule).filter(|comment| !comment.is_empty()) {
                given.push_str(&format!(" comment '{comment}'"));
            }

            out.push_str(&format!("ufw allow {given}\n"));
        }

        out
    }
}

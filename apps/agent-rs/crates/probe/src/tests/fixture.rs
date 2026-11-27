use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;

use sys::fake::FakeSys;

use crate::{AGENT_PATH, Options};

pub const PROJECTS_PLACEHOLDER: &str = "%PROJECTS%";
pub const AGENT_PLACEHOLDER: &str = "%AGENT%";
const REPLIES_VARIABLE: &str = "PUPITRE_FAKE_REPLIES";

pub const FAKE_PROGRAMS: [&str; 7] = ["uname", "free", "df", "ss", "netstat", "sudo", "id"];

const FAKE_PROGRAM: &str = r#"#!/bin/sh
name=${0##*/}
key=$name
for argument in "$@"; do
  key="$key $argument"
done
safe=$(printf '%s' "$key" | tr -c 'A-Za-z0-9' '_')
[ -f "$PUPITRE_FAKE_REPLIES/$name.absent" ] && exit 127
[ -f "$PUPITRE_FAKE_REPLIES/$name.fail" ] && exit 1
[ -f "$PUPITRE_FAKE_REPLIES/$safe.fail" ] && exit 1
[ -f "$PUPITRE_FAKE_REPLIES/$safe.out" ] && cat "$PUPITRE_FAKE_REPLIES/$safe.out"
exit 0
"#;

pub const FREE_OUTPUT: &str = "               total        used        free      shared  buff/cache   available
Mem:      8324046848  1073741824  6174015488     1048576  1076289536  7062454272
Swap:     2147483648           0  2147483648
";

pub const DF_OUTPUT: &str = "Filesystem     1B-blocks        Used   Available Capacity Mounted on
/dev/sda1    84140195840 41051881472 42988314368      49% /
";

const SSH_ONLY: &str = r#"State  Recv-Q Send-Q     Local Address:Port  Peer Address:Port Process
LISTEN 0      128              0.0.0.0:22         0.0.0.0:*     users:(("sshd",pid=901,fd=3))
LISTEN 0      128                 [::]:22            [::]:*     users:(("sshd",pid=901,fd=4))
"#;

pub const NETSTAT_OUTPUT: &str = "Active Internet connections (only servers)
Proto Recv-Q Send-Q Local Address           Foreign Address         State       PID/Program name
tcp        0      0 0.0.0.0:22              0.0.0.0:*               LISTEN      901/sshd: /usr/sbin
tcp        0      0 0.0.0.0:443             0.0.0.0:*               LISTEN      1042/nginx: master
tcp6       0      0 :::22                   :::*                    LISTEN      901/sshd: /usr/sbin
tcp        0      0 127.0.0.1:3306          0.0.0.0:*               LISTEN      -
udp        0      0 0.0.0.0:68              0.0.0.0:*                           700/dhclient
";

/// One machine played twice, on FakeSys for the Rust probe and on a fake root and PATH for probe.sh.
#[derive(Clone, Default)]
pub struct Fixture {
    pub files: BTreeMap<String, String>,
    pub dirs: Vec<String>,
    pub replies: BTreeMap<String, String>,
    pub absent: Vec<String>,
    pub failing: Vec<String>,
    /// Fails one command line, where failing fails every call of a program.
    pub failing_lines: Vec<String>,
    pub agent: String,
    pub current: String,
}

fn owned(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

pub fn bare_ubuntu() -> Fixture {
    Fixture {
        files: owned(&[
            ("/etc/os-release", "PRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\nID=ubuntu\nID_LIKE=debian\nVERSION_ID=\"24.04\"\n"),
            (
                "/etc/passwd",
                "root:x:0:0:root:/root:/bin/bash\ndaemon:x:1:1:daemon:/usr/sbin:/usr/sbin/nologin\nsystemd-network:x:998:998::/:/usr/sbin/nologin\nnobody:x:65534:65534:nobody:/nonexistent:/usr/sbin/nologin\n",
            ),
            ("/proc/meminfo", "MemTotal:        8128952 kB\nMemFree:         6029312 kB\n"),
        ]),
        replies: owned(&[
            ("uname -m", "x86_64\n"),
            ("free -b", FREE_OUTPUT),
            ("id -u", "501\n"),
            ("df -P -B1 /", DF_OUTPUT),
            (&format!("df -P -B1 {PROJECTS_PLACEHOLDER}"), DF_OUTPUT),
            ("ss -ltnp", SSH_ONLY),
        ]),
        absent: vec!["netstat".into()],
        current: "0.2.0".into(),
        ..Fixture::default()
    }
}

pub fn unreadable() -> Fixture {
    Fixture { absent: FAKE_PROGRAMS.map(str::to_string).to_vec(), current: "0.2.0".into(), ..Fixture::default() }
}

pub fn projects_dir(root: &str) -> String {
    format!("{root}/home/dev/projects")
}

impl Fixture {
    fn failing_lines(&self, root: &str) -> Vec<String> {
        self.failing_lines.iter().map(|line| line.replace(AGENT_PLACEHOLDER, &format!("{root}{AGENT_PATH}"))).collect()
    }

    fn replies(&self, root: &str) -> BTreeMap<String, String> {
        let mut expanded: BTreeMap<String, String> =
            self.replies.iter().map(|(key, reply)| (key.replace(PROJECTS_PLACEHOLDER, &projects_dir(root)), reply.clone())).collect();

        if !self.agent.is_empty() {
            expanded.insert(format!("{root}{AGENT_PATH} version"), format!("pupitred {}\n", self.agent));
        }

        expanded
    }

    pub fn options(&self, root: &str) -> Options {
        let fake = FakeSys::new();

        {
            let mut state = fake.lock();

            for (path, content) in &self.files {
                state.files.insert(format!("{root}{path}"), content.clone().into_bytes());
            }

            for dir in &self.dirs {
                state.dirs.insert(format!("{root}{dir}"));
            }

            state.replies.extend(self.replies(root));

            for program in self.absent.iter().chain(&self.failing) {
                state.fail_program(program, &format!("{program} : indisponible"));
            }

            for line in self.failing_lines(root) {
                state.fail_line(&line, &format!("{line} : refusé"));
            }

            state.dirs.insert(projects_dir(root));

            if !self.agent.is_empty() {
                state.files.insert(format!("{root}{AGENT_PATH}"), b"#!/bin/sh\n".to_vec());
            }
        }

        Options { sys: Arc::new(fake), root: root.to_string(), projects_dir: projects_dir(root), version: self.current.clone() }
    }

    pub fn on_disk(&self, root: &str) -> Vec<(String, String)> {
        let replies = format!("{root}/.replies");
        let bin = format!("{root}/.bin");

        for dir in [&replies, &bin, &projects_dir(root)] {
            fs::create_dir_all(dir).unwrap();
        }

        for (path, content) in &self.files {
            write(&format!("{root}{path}"), content, 0o644);
        }

        for dir in &self.dirs {
            fs::create_dir_all(format!("{root}{dir}")).unwrap();
        }

        for (key, reply) in self.replies(root) {
            write(&format!("{replies}/{}.out", sanitize(&key)), &reply, 0o644);
        }

        for program in &self.absent {
            write(&format!("{replies}/{program}.absent"), "", 0o644);
        }

        for program in &self.failing {
            write(&format!("{replies}/{program}.fail"), "", 0o644);
        }

        for line in self.failing_lines(root) {
            write(&format!("{replies}/{}.fail", sanitize(&line)), "", 0o644);
        }

        for program in FAKE_PROGRAMS {
            write(&format!("{bin}/{program}"), FAKE_PROGRAM, 0o755);
        }

        if !self.agent.is_empty() {
            write(&format!("{root}{AGENT_PATH}"), &format!("#!/bin/sh\nprintf 'pupitred {}\\n'\n", self.agent), 0o755);
        }

        vec![("PATH".into(), format!("{bin}:/usr/bin:/bin")), (REPLIES_VARIABLE.into(), replies)]
    }
}

fn sanitize(key: &str) -> String {
    key.bytes().map(|byte| if byte.is_ascii_alphanumeric() { byte as char } else { '_' }).collect()
}

fn write(path: &str, content: &str, mode: u32) {
    if let Some(parent) = Path::new(path).parent() {
        fs::create_dir_all(parent).unwrap();
    }

    fs::write(path, content).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

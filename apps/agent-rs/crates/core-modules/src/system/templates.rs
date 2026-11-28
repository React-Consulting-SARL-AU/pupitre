pub(super) const SYSCTL: &str = "fs.inotify.max_user_watches=524288\nfs.inotify.max_user_instances=1024\nvm.swappiness=10\n";

pub(super) const APT_PERIODIC: &str = r#"APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
Unattended-Upgrade::Automatic-Reboot "false";
Unattended-Upgrade::Remove-Unused-Dependencies "true";
"#;

pub(super) const ZSHRC_BASE: &str = r#"setopt AUTO_CD HIST_IGNORE_DUPS SHARE_HISTORY INTERACTIVE_COMMENTS
HISTSIZE=50000
SAVEHIST=50000
HISTFILE=$HOME/.zsh_history
autoload -Uz compinit && compinit -u
autoload -Uz add-zsh-hook vcs_info
add-zsh-hook precmd vcs_info
zstyle ':vcs_info:git:*' formats ' %F{green}%b%f'
setopt PROMPT_SUBST
PROMPT='%F{cyan}%~%f${vcs_info_msg_0_} %F{yellow}❯%f '
alias p='cd "$PROJECTS_DIR"'
alias ll='ls -lah --color=auto'
alias gs='git status -sb'
"#;

const PROJECTS: &str = "@PROJECTS@";
const BINARY: &str = "@BINARY@";

/// OSC 133 (prompt, input, command, exit code) and OSC 7 (folder), read by the app's terminal; the PUPITRE_* of the folder at each prompt and each cd.
const ZSHRC_BLOCK: &str = r#"export PROJECTS_DIR=@PROJECTS@ PUPITRE_PROJECTS_DIR=@PROJECTS@ PUPITRE=1
[[ -x "$HOME/.local/bin/mise" ]] && eval "$("$HOME/.local/bin/mise" activate zsh)"
autoload -Uz add-zsh-hook
_pupitre_env() { [[ -x @BINARY@ ]] && eval "$(@BINARY@ env 2>/dev/null)"; }
_pupitre_cwd() { printf '\e]7;file://%s%s\a' "${HOST:-}" "${PWD// /%20}"; }
_pupitre_precmd() {
  local code=$?
  printf '\e]133;D;%s\a' "$code"
  _pupitre_cwd
  _pupitre_env
  printf '\e]133;A\a'
  [[ $PS1 == *$'\e]133;B'* ]] || PS1="${PS1}%{"$'\e]133;B\a'"%}"
}
_pupitre_preexec() { printf '\e]133;C\a'; }
add-zsh-hook precmd _pupitre_precmd
add-zsh-hook preexec _pupitre_preexec
add-zsh-hook chpwd _pupitre_env
"#;

/// The same markers in bash, guarded rather than returned from because .bashrc goes on being read after it; _pupitre_env runs inside the precmd, where the DEBUG trap cannot take it for the user's command.
const BASHRC_BLOCK: &str = r#"export PROJECTS_DIR=@PROJECTS@ PUPITRE_PROJECTS_DIR=@PROJECTS@ PUPITRE=1
[ -x "$HOME/.local/bin/mise" ] && eval "$("$HOME/.local/bin/mise" activate bash)"
if [[ $- == *i* && -z ${_PUPITRE_INTEGRATION:-} ]]; then
  _PUPITRE_INTEGRATION=1
  _pupitre_env() { [ -x @BINARY@ ] && eval "$(@BINARY@ env 2>/dev/null)"; }
  _pupitre_cwd() { printf '\e]7;file://%s%s\a' "${HOSTNAME:-}" "${PWD// /%20}"; }
  _pupitre_precmd() {
    local code=$?
    printf '\e]133;D;%s\a' "$code"
    _pupitre_cwd
    _pupitre_env
    printf '\e]133;A\a'
    _pupitre_running=
    [[ $PS1 == *'\e]133;B'* ]] || PS1="${PS1}\[\e]133;B\a\]"
  }
  _pupitre_preexec() {
    [[ -n ${_pupitre_running:-} || $BASH_COMMAND == _pupitre_precmd* ]] && return
    _pupitre_running=1
    printf '\e]133;C\a'
  }
  PROMPT_COMMAND="_pupitre_precmd${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
  trap '_pupitre_preexec' DEBUG
fi
"#;

pub(super) const TMUX_CONF: &str = r#"set -g default-terminal "tmux-256color"
set -ga terminal-overrides ",xterm-256color:Tc,xterm-ghostty:Tc"
set -g mouse on
set -g history-limit 50000
set -g base-index 1
setw -g pane-base-index 1
set -g renumber-windows on
set -sg escape-time 10
set -g status-left ' #S '
set -g status-right ' %H:%M '
bind r source-file ~/.tmux.conf \; display "tmux reloaded"
"#;

/// copytruncate: the agent keeps its journal open in append mode, and a rename would leave it writing the rotated copy.
pub(super) fn agent_log_rotation() -> String {
    format!(
        "{} {{\n\tdaily\n\tmaxsize 20M\n\trotate 5\n\tcompress\n\tdelaycompress\n\tmissingok\n\tnotifempty\n\tcopytruncate\n}}\n",
        modules::DEFAULT_LOG_PATH
    )
}

pub(super) fn zshrc_block(projects_dir: &str) -> String {
    filled(ZSHRC_BLOCK, projects_dir)
}

pub(super) fn bashrc_block(projects_dir: &str) -> String {
    filled(BASHRC_BLOCK, projects_dir)
}

/// The values go in after the markers are found, so a folder named like a marker stays as typed.
fn filled(template: &str, projects_dir: &str) -> String {
    template.replace(BINARY, devcli::BINARY).replace(PROJECTS, &shell_quote(projects_dir))
}

pub(super) fn git_identity(name: &str, email: &str) -> String {
    format!("[user]\n\tname = {}\n\temail = {}\n", git_quote(name), git_quote(email))
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

fn git_quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', r"\\").replace('"', "\\\""))
}

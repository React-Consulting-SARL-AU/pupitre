use std::fmt;
use std::io;

use crate::{ExitError, Output};

/// Every failure keeps the text Go would have printed, since it is interpolated into the catalogue's sentences.
#[derive(Debug)]
pub enum Error {
    /// The program ran and failed; what it printed stays readable, as Go hands back `out` beside the error.
    Exit { exit: ExitError, output: Output },
    /// *os.PathError: "open /etc/pupitre/env: no such file or directory"; an empty op prints the cause alone.
    Io { op: String, path: String, source: io::Error },
    /// A fmt.Errorf of its own, already worded.
    Message(String),
    /// fmt.Errorf("%s: %w"): the cause keeps its identity under the added words.
    Wrap { context: String, source: Box<Error> },
    /// A command that failed past its start other than by its exit code: what it printed stays readable.
    Partial { error: Box<Error>, output: Output },
}

/// Go's error values that carry no errno, matched as errors.Is matches them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sentinel {
    /// sys.ErrNotRegular: a pipe opened for reading would hold the session until someone writes into it.
    NotRegular,
    /// bufio.ErrTooLong.
    TooLong,
    /// fs.ErrNotExist.
    NotExist,
    /// fs.ErrExist.
    Exist,
    /// fs.ErrInvalid.
    Invalid,
    /// os.ErrClosed.
    Closed,
    PathEscapes,
    EmptyPath,
    NotADirectory,
    UnsupportedMode,
    UntrustedLink,
    Changed,
    /// exec.ErrWaitDelay.
    WaitDelay,
}

impl Sentinel {
    fn text(self) -> &'static str {
        match self {
            Sentinel::NotRegular => "not a regular file",
            Sentinel::TooLong => "bufio.Scanner: token too long",
            Sentinel::NotExist => "file does not exist",
            Sentinel::Exist => "file already exists",
            Sentinel::Invalid => "invalid argument",
            Sentinel::Closed => "file already closed",
            Sentinel::PathEscapes => "path escapes from parent",
            Sentinel::EmptyPath => "empty path",
            Sentinel::NotADirectory => "not a directory",
            Sentinel::UnsupportedMode => "unsupported file mode",
            Sentinel::UntrustedLink => "link another account could have planted",
            Sentinel::Changed => "changed while it was opened",
            Sentinel::WaitDelay => "exec: WaitDelay expired before I/O complete",
        }
    }
}

impl fmt::Display for Sentinel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text())
    }
}

impl std::error::Error for Sentinel {}

impl From<Sentinel> for io::Error {
    fn from(sentinel: Sentinel) -> io::Error {
        let kind = match sentinel {
            Sentinel::NotExist => io::ErrorKind::NotFound,
            Sentinel::Exist => io::ErrorKind::AlreadyExists,
            _ => io::ErrorKind::Other,
        };

        io::Error::new(kind, sentinel)
    }
}

impl From<Sentinel> for Error {
    fn from(sentinel: Sentinel) -> Error {
        Error::io("", "", sentinel.into())
    }
}

impl Error {
    pub fn io(op: &str, path: &str, source: io::Error) -> Error {
        Error::Io { op: op.to_string(), path: path.to_string(), source }
    }

    pub fn message(text: impl Into<String>) -> Error {
        Error::Message(text.into())
    }

    /// errors.Is(err, fs.ErrNotExist).
    pub fn is_not_exist(&self) -> bool {
        self.cause().is_some_and(|source| source.kind() == io::ErrorKind::NotFound)
    }

    /// errors.Is(err, target) for one of Go's sentinel values.
    pub fn is(&self, sentinel: Sentinel) -> bool {
        self.cause().and_then(|source| source.get_ref()).and_then(|inner| inner.downcast_ref::<Sentinel>()) == Some(&sentinel)
    }

    /// errors.Is(err, syscall.Errno(code)).
    pub fn errno(&self) -> Option<i32> {
        self.cause().and_then(io::Error::raw_os_error)
    }

    pub fn exit(&self) -> Option<&ExitError> {
        match self {
            Error::Exit { exit, .. } => Some(exit),
            Error::Wrap { source, .. } => source.exit(),
            Error::Partial { error, .. } => error.exit(),
            _ => None,
        }
    }

    pub fn output(&self) -> Option<&Output> {
        match self {
            Error::Exit { output, .. } | Error::Partial { output, .. } => Some(output),
            _ => None,
        }
    }

    /// The innermost io::Error, through wrapping and nested path errors.
    fn cause(&self) -> Option<&io::Error> {
        match self {
            Error::Io { source, .. } => match source.get_ref().and_then(|inner| inner.downcast_ref::<Error>()) {
                Some(nested) => nested.cause(),
                None => Some(source),
            },
            Error::Wrap { source, .. } => source.cause(),
            Error::Partial { error, .. } => error.cause(),
            Error::Exit { .. } | Error::Message(_) => None,
        }
    }
}

/// A *PathError whose cause is itself a *PathError keeps both texts and the inner identity.
impl From<Error> for io::Error {
    fn from(error: Error) -> io::Error {
        match error {
            Error::Io { op, path, source } if op.is_empty() && path.is_empty() => source,
            error => {
                let kind = error.cause().map_or(io::ErrorKind::Other, io::Error::kind);

                io::Error::new(kind, error)
            }
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Exit { exit, .. } => exit.fmt(f),
            Error::Io { op, source, .. } if op.is_empty() => f.write_str(&gocompat::errno::io_text(source)),
            Error::Io { op, path, source } => f.write_str(&gocompat::errno::path_error(op, path, source)),
            Error::Message(text) => f.write_str(text),
            Error::Wrap { context, source } => write!(f, "{context}: {source}"),
            Error::Partial { error, .. } => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_print_and_match_as_go_does() {
        let refused = Error::io("read", "pipe", Sentinel::NotRegular.into());
        let nested = Error::io("open", "/home/dev", Error::io("readlinkat", "dev", io::Error::from_raw_os_error(libc::EACCES)).into());

        assert_eq!(refused.to_string(), "read pipe: not a regular file");
        assert!(refused.is(Sentinel::NotRegular) && !refused.is_not_exist());
        assert_eq!(nested.to_string(), "open /home/dev: readlinkat dev: permission denied");
        assert_eq!(nested.errno(), Some(libc::EACCES));
        assert!(Error::io("mkdir", "/x", Sentinel::NotExist.into()).is_not_exist());
        assert_eq!(Error::from(Sentinel::Exist).to_string(), "file already exists");
        assert_eq!(
            Error::Wrap { context: "sh".into(), source: Box::new(Sentinel::TooLong.into()) }.to_string(),
            "sh: bufio.Scanner: token too long"
        );
    }
}

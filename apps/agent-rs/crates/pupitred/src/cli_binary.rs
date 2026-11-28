use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};

use gocompat::json::Value;
use i18n::t;
use selfupdate::{Staged, Upgrader};

use crate::{Input, Stream, usage};

const MAX_PUSHED_BYTES: usize = 256 << 20;
const MAX_HEADER_BYTES: usize = 4 << 10;

/// sudo runs exactly `pupitred binary install` without a password: the signed header rides stdin, any flag needs the password.
pub(crate) fn run_binary(
    upgrader: &Upgrader,
    binary_path: &str,
    args: &[String],
    stdin: Input,
    stdout: &mut Stream,
    stderr: &mut Stream,
) -> i32 {
    let Some(mut staged) = staged_from(args, stderr) else {
        usage(stderr);
        return 2;
    };

    let mut input = BufReader::with_capacity(MAX_HEADER_BYTES, stdin);

    let (version, signature) = match read_header(&mut input) {
        Ok(header) => header,
        Err(error) => {
            let _ = writeln!(stderr, "{}", t!("cli.binary.header.invalid", error));
            let _ = writeln!(stderr, "{}", t!("cli.binary.header.fix"));
            return 1;
        }
    };

    let mut binary = Vec::new();
    let read = input.take(MAX_PUSHED_BYTES as u64 + 1).read_to_end(&mut binary).map_err(|error| error.to_string());

    let refused = match read {
        Err(error) => Some(error),
        Ok(_) if binary.is_empty() => Some(t!("cli.binary.empty")),
        Ok(_) if binary.len() > MAX_PUSHED_BYTES => Some(t!("cli.binary.too_large", MAX_PUSHED_BYTES >> 20)),
        Ok(_) => None,
    };

    if let Some(refusal) = refused {
        let _ = writeln!(stderr, "{refusal}");
        return 1;
    }

    staged.version = version;
    staged.signature = signature;
    staged.binary = binary;

    match upgrader.place(&staged) {
        Err(selfupdate::Error::Refused(refusal)) => return devcli::print_failure(stderr, &refusal),
        Err(failure) => return devcli::print_failure(stderr, &failure),
        Ok(_) => {}
    }

    let _ = writeln!(stdout, "{}  {binary_path}", selfupdate::fingerprint(&staged.binary));

    0
}

fn staged_from(args: &[String], stderr: &mut Stream) -> Option<Staged> {
    if args.first().is_none_or(|verb| verb != "install") {
        return None;
    }

    let mut staged = Staged::default();
    let mut seen = BTreeSet::new();

    for arg in &args[1..] {
        let first = seen.insert(arg.as_str());

        match arg.as_str() {
            "--privileged" if first => staged.privileged = true,
            "--allow-downgrade" if first => {
                staged.allow_downgrade = true;
                staged.privileged = true;
            }
            _ => {
                let _ = writeln!(stderr, "{}", t!("cli.binary.argument.unknown", arg));
                return None;
            }
        }
    }

    Some(staged)
}

/// The first line, as a json.Decoder that disallows unknown fields reads it: its first value only, keys matched without case.
fn read_header(input: &mut impl BufRead) -> Result<(String, String), String> {
    let line = first_line(input)?;

    let Some(value) = serde_json::Deserializer::from_slice(&line).into_iter::<Value>().next() else {
        return Err("EOF".to_string());
    };

    let object = match value.map_err(|error| error.to_string())? {
        Value::Object(object) => object,
        Value::Null => Default::default(),
        other => return Err(format!("json: cannot unmarshal {} into Go value of type main.pushedHeader", kind(&other))),
    };

    let (mut version, mut signature) = (String::new(), String::new());

    for (key, value) in object {
        let field = if key.eq_ignore_ascii_case("version") {
            &mut version
        } else if key.eq_ignore_ascii_case("signature") {
            &mut signature
        } else {
            return Err(format!("json: unknown field {}", gocompat::fmt::quote(&key)));
        };

        match value {
            Value::String(text) => *field = text,
            Value::Null => {}
            _ => return Err(format!("json: cannot unmarshal {} into Go struct field pushedHeader.{} of type string", kind(&value), key)),
        }
    }

    if version.is_empty() || version.contains([' ', '\t', '\n', '\r']) {
        return Err(t!("cli.binary.version.expected"));
    }

    Ok((version, signature))
}

/// bufio.Reader.ReadSlice('\n') on a reader of MAX_HEADER_BYTES: a longer line fills the buffer and is refused.
fn first_line(input: &mut impl BufRead) -> Result<Vec<u8>, String> {
    let mut line = Vec::new();

    loop {
        let available = input.fill_buf().map_err(|error| error.to_string())?;
        if available.is_empty() {
            return Err("EOF".to_string());
        }

        let room = MAX_HEADER_BYTES - line.len();
        let window = &available[..available.len().min(room)];

        if let Some(end) = window.iter().position(|byte| *byte == b'\n') {
            line.extend_from_slice(&window[..=end]);
            input.consume(end + 1);

            return Ok(line);
        }

        let taken = window.len();
        line.extend_from_slice(window);
        input.consume(taken);

        if line.len() == MAX_HEADER_BYTES {
            return Err("bufio: buffer full".to_string());
        }
    }
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
        Value::String(_) | Value::Null => "string",
    }
}

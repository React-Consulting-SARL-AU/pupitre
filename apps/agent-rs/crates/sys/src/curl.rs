/// A stalled vendor is dropped well before the 30-minute default, since the install lock is held meanwhile.
const CONNECT_SECONDS: u32 = 20;
const STALL_BYTES: u32 = 1024;
const STALL_SECONDS: u32 = 60;
const TEXT_SECONDS: u32 = 120;
const FILE_SECONDS: u32 = 25 * 60;

pub fn curl_text<S: AsRef<str>>(args: &[S]) -> Vec<String> {
    curl("-fsSL", TEXT_SECONDS, args)
}

pub fn curl_file(path: &str, url: &str) -> Vec<String> {
    curl("-fsSL", FILE_SECONDS, &["-o", path, url])
}

pub fn curl_redirect(url: &str) -> Vec<String> {
    curl("-fsS", TEXT_SECONDS, &["-o", "/dev/null", "-w", "%{redirect_url}", url])
}

fn curl<S: AsRef<str>>(flags: &str, max_seconds: u32, args: &[S]) -> Vec<String> {
    let mut argv: Vec<String> = ["curl", flags, "--proto", "=https", "--tlsv1.2", "--connect-timeout"].map(String::from).to_vec();

    argv.push(CONNECT_SECONDS.to_string());
    argv.extend(["--speed-limit".to_string(), STALL_BYTES.to_string(), "--speed-time".to_string(), STALL_SECONDS.to_string()]);
    argv.extend(["--max-time".to_string(), max_seconds.to_string()]);
    argv.extend(args.iter().map(|word| word.as_ref().to_string()));

    argv
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DEFAULT_TIMEOUT;

    fn flag(argv: &[String], name: &str) -> Option<u64> {
        let at = argv.iter().position(|word| word == name)?;

        argv.get(at + 1)?.parse().ok()
    }

    #[test]
    fn every_curl_gives_up_well_before_the_command_timeout() {
        for (name, argv) in [
            ("text", curl_text(&["https://example.org/index.json"])),
            ("file", curl_file("/var/lib/pupitre/downloads/tool", "https://example.org/tool")),
            ("redirect", curl_redirect("https://example.org/latest")),
        ] {
            assert!(argv[0] == "curl" && argv[argv.len() - 1].starts_with("https://"), "{name}: argv = {argv:?}");

            for required in ["--proto", "--tlsv1.2", "--connect-timeout", "--speed-time", "--max-time"] {
                assert!(argv.iter().any(|word| word == required), "{name}: {required} missing from {argv:?}");
            }

            let seconds = flag(&argv, "--max-time");
            assert!(seconds.is_some_and(|seconds| seconds < DEFAULT_TIMEOUT.as_secs()), "{name}: --max-time {seconds:?}");
        }
    }

    #[test]
    fn only_the_redirect_reader_does_not_follow() {
        assert!(!curl_redirect("https://example.org/latest").contains(&"-fsSL".to_string()));
        assert!(curl_text(&["https://example.org"]).contains(&"-fsSL".to_string()));
    }

    #[test]
    fn the_arguments_keep_go_order() {
        assert_eq!(
            curl_redirect("https://example.org/latest").join(" "),
            "curl -fsS --proto =https --tlsv1.2 --connect-timeout 20 --speed-limit 1024 --speed-time 60 --max-time 120 -o /dev/null -w %{redirect_url} https://example.org/latest"
        );
    }
}

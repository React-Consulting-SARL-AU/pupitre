//! The sudo password this computer gives `dev`, and the `crypt` hash the server is sent in its place.

use sha2::{Digest, Sha512};

/// No look-alike characters: six groups of four give about 119 bits and stay readable over the phone.
const ALPHABET: &[u8] = b"23456789abcdefghjkmnpqrstuvwxyz";
const GROUPS: usize = 6;
const GROUP_LENGTH: usize = 4;

const CRYPT_ALPHABET: &[u8] = b"./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const SALT_LENGTH: usize = 16;
const DEFAULT_ROUNDS: u32 = 5000;

/// A few dozen milliseconds per sudo check on the server.
pub const SUDO_HASH_ROUNDS: u32 = 100_000;

/// Digest bytes per four-character group, in glibc's order.
const ENCODING_ORDER: [(usize, usize, usize); 21] = [
    (0, 21, 42),
    (22, 43, 1),
    (44, 2, 23),
    (3, 24, 45),
    (25, 46, 4),
    (47, 5, 26),
    (6, 27, 48),
    (28, 49, 7),
    (50, 8, 29),
    (9, 30, 51),
    (31, 52, 10),
    (53, 11, 32),
    (12, 33, 54),
    (34, 55, 13),
    (56, 14, 35),
    (15, 36, 57),
    (37, 58, 16),
    (59, 17, 38),
    (18, 39, 60),
    (40, 61, 19),
    (62, 20, 41),
];

/// Uniform below `max`, from the system's randomness.
fn draw(max: usize) -> usize {
    let limit = u32::MAX - u32::MAX % max as u32;

    loop {
        let mut bytes = [0_u8; 4];

        getrandom::fill(&mut bytes).unwrap_or_else(|error| panic!("no system randomness: {error}"));

        let value = u32::from_le_bytes(bytes);

        if value < limit {
            return (value % max as u32) as usize;
        }
    }
}

fn picked(alphabet: &[u8], length: usize) -> String {
    (0..length)
        .map(|_| alphabet[draw(alphabet.len())] as char)
        .collect()
}

pub fn draw_sudo_password() -> String {
    (0..GROUPS)
        .map(|_| picked(ALPHABET, GROUP_LENGTH))
        .collect::<Vec<_>>()
        .join("-")
}

pub fn hash_sudo_password(password: &str) -> String {
    sha512_crypt(
        password,
        &picked(CRYPT_ALPHABET, SALT_LENGTH),
        Some(SUDO_HASH_ROUNDS),
    )
}

fn sha512(parts: &[&[u8]]) -> Vec<u8> {
    let mut hash = Sha512::new();

    for part in parts {
        hash.update(part);
    }

    hash.finalize().to_vec()
}

fn stretched(digest: &[u8], length: usize) -> Vec<u8> {
    digest.iter().copied().cycle().take(length).collect()
}

fn encode(digest: &[u8]) -> String {
    let mut text = String::new();
    let mut put = |value: u32, count: usize| {
        let mut rest = value;

        for _ in 0..count {
            text.push(CRYPT_ALPHABET[(rest % 64) as usize] as char);
            rest /= 64;
        }
    };

    for (high, middle, low) in ENCODING_ORDER {
        put(
            (u32::from(digest[high]) << 16)
                | (u32::from(digest[middle]) << 8)
                | u32::from(digest[low]),
            4,
        );
    }

    put(u32::from(digest[63]), 2);

    text
}

/// Drepper's SHA-512 crypt, as glibc and `chpasswd -e` read it; default rounds are left out of the output.
pub fn sha512_crypt(password: &str, salt: &str, rounds: Option<u32>) -> String {
    let key = password.as_bytes();
    let cut: String = salt.chars().take(SALT_LENGTH).collect();
    let seasoning = cut.as_bytes();
    let turns = rounds.unwrap_or(DEFAULT_ROUNDS);

    let alternate = sha512(&[key, seasoning, key]);
    let mut first = Sha512::new();

    first.update(key);
    first.update(seasoning);

    let mut left = key.len();

    while left > 0 {
        first.update(&alternate[..left.min(64)]);
        left = left.saturating_sub(64);
    }

    let mut bits = key.len();

    while bits > 0 {
        if bits % 2 == 1 {
            first.update(&alternate);
        } else {
            first.update(key);
        }

        bits /= 2;
    }

    let mut current = first.finalize().to_vec();
    let p = stretched(&sha512(&vec![key; key.len()]), key.len());
    let s = stretched(
        &sha512(&vec![seasoning; 16 + usize::from(current[0])]),
        seasoning.len(),
    );

    for round in 0..turns {
        let mut step = Sha512::new();
        let odd = round % 2 == 1;

        step.update(if odd { &p } else { &current });

        if round % 3 != 0 {
            step.update(&s);
        }

        if round % 7 != 0 {
            step.update(&p);
        }

        step.update(if odd { &current } else { &p });
        current = step.finalize().to_vec();
    }

    let prefix = match rounds {
        None => "$6$".to_owned(),
        Some(rounds) => format!("$6$rounds={rounds}$"),
    };

    format!("{prefix}{cut}${}", encode(&current))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reference vectors of Drepper's specification, as glibc checks them.
    #[test]
    fn the_hash_is_glibcs_for_its_reference_vectors() {
        assert_eq!(
            sha512_crypt("Hello world!", "saltstring", None),
            "$6$saltstring$svn8UoSVapNtMuq1ukKS4tPQd8iKwSMHWjl/O817G3uBnIFNjnQJuesI68u4OTLiBFdcbYEdFCoEOfaS35inz1"
        );
        assert_eq!(
            sha512_crypt("Hello world!", "saltstringsaltstring", Some(10_000)),
            "$6$rounds=10000$saltstringsaltst$OW1/O6BYHV6BcXZu8QVeXbDWra3Oeqh0sbHbbMCVNSnCM/UrjmM0Dp8vOuZeHBy/YTBmSK6H9qs/y3RnOaw5v."
        );
    }

    #[test]
    fn a_drawn_password_reads_in_six_groups_without_look_alikes() {
        let password = draw_sudo_password();
        let groups: Vec<&str> = password.split('-').collect();

        assert_eq!(groups.len(), GROUPS);
        assert!(groups.iter().all(|group| group.len() == GROUP_LENGTH));
        assert!(!password.contains(['0', '1', 'l', 'o', 'i']));
        assert!(hash_sudo_password(&password).starts_with("$6$rounds=100000$"));
    }
}

use std::cmp::Ordering;

struct Parsed<'a> {
    core: [i64; 3],
    prerelease: Vec<&'a str>,
}

/// Must order exactly like the platform: build metadata ignored, prerelease below its release, non-semver by string.
pub fn compare_versions(left: &str, right: &str) -> Ordering {
    let (Some(left_parsed), Some(right_parsed)) = (parse_version(left), parse_version(right)) else {
        return left.cmp(right);
    };

    left_parsed.core.cmp(&right_parsed.core).then_with(|| compare_prerelease(&left_parsed.prerelease, &right_parsed.prerelease))
}

pub fn older(candidate: &str, reference: &str) -> bool {
    compare_versions(candidate, reference) == Ordering::Less
}

pub(crate) fn is_semver(value: &str) -> bool {
    parse_version(value).is_some()
}

/// strconv.Atoi: an optional sign, then ASCII digits that fit an int.
fn atoi(text: &str) -> Option<i64> {
    text.parse().ok()
}

fn parse_version(value: &str) -> Option<Parsed<'_>> {
    let value = value.split_once('+').map_or(value, |(kept, _)| kept);

    let (core, prerelease) = match value.split_once('-') {
        Some((core, rest)) => (core, rest.split('.').collect()),
        None => (value, Vec::new()),
    };

    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return None;
    }

    let mut parsed = Parsed { core: [0; 3], prerelease };

    for (index, part) in parts.iter().enumerate() {
        parsed.core[index] = atoi(part).filter(|number| *number >= 0)?;
    }

    if parsed.prerelease.iter().any(|identifier| identifier.is_empty()) {
        return None;
    }

    Some(parsed)
}

fn compare_prerelease(left: &[&str], right: &[&str]) -> Ordering {
    if left.is_empty() || right.is_empty() {
        return right.len().cmp(&left.len());
    }

    for (index, identifier) in left.iter().enumerate() {
        let Some(other) = right.get(index) else {
            return Ordering::Greater;
        };

        let verdict = compare_identifiers(identifier, other);
        if verdict != Ordering::Equal {
            return verdict;
        }
    }

    left.len().cmp(&right.len())
}

fn compare_identifiers(left: &str, right: &str) -> Ordering {
    match (atoi(left), atoi(right)) {
        (Some(left), Some(right)) => left.cmp(&right),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => left.cmp(right),
    }
}

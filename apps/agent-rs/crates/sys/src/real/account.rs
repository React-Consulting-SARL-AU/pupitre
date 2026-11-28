use crate::{Error, Result};

/// os/user.User reduced to what the agent reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Account {
    pub name: String,
    pub uid: String,
    pub gid: String,
}

fn unknown_user(name: &str) -> Error {
    Error::message(format!("user: unknown user {name}"))
}

fn unknown_userid(uid: i64) -> Error {
    Error::message(format!("user: unknown userid {uid}"))
}

fn unknown_group(name: &str) -> Error {
    Error::message(format!("group: unknown group {name}"))
}

/// strconv.Atoi on a 64-bit build.
pub(crate) fn atoi(text: &str) -> Option<i64> {
    text.parse().ok()
}

/// strconv.ParseUint(text, 10, 32).
pub(crate) fn parse_u32(text: &str) -> Result<u32> {
    if text.starts_with('+') {
        return Err(Error::message(gocompat::sprintf!("strconv.ParseUint: parsing %q: invalid syntax", text)));
    }

    text.parse().map_err(|error: std::num::ParseIntError| {
        let reason = match error.kind() {
            std::num::IntErrorKind::PosOverflow => "value out of range",
            _ => "invalid syntax",
        };

        Error::message(gocompat::sprintf!("strconv.ParseUint: parsing %q: %s", text, reason))
    })
}

#[cfg(target_os = "linux")]
pub(crate) use files::{group_ids, lookup, lookup_group, lookup_id};

#[cfg(not(target_os = "linux"))]
pub(crate) use system::{group_ids, lookup, lookup_group, lookup_id};

/// The static Linux build reads the files as Go's pure os/user does, never NSS.
#[cfg(target_os = "linux")]
mod files {
    use super::{Account, atoi, unknown_group, unknown_user, unknown_userid};
    use crate::{Error, Result};

    const USERS: &str = "/etc/passwd";
    const GROUPS: &str = "/etc/group";

    fn lines(path: &str) -> Result<Vec<String>> {
        let content = std::fs::read(path).map_err(|error| Error::io("open", path, error))?;

        Ok(String::from_utf8_lossy(&content).split('\n').map(|line| line.trim().to_string()).collect())
    }

    fn find_user(field: usize, value: &str) -> Result<Option<Account>> {
        for line in lines(USERS)? {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            let parts: Vec<&str> = line.splitn(7, ':').collect();
            if parts.len() < 6 || parts[field] != value || parts[0].is_empty() || parts[0].starts_with(['+', '-']) {
                continue;
            }

            if atoi(parts[2]).is_none() || atoi(parts[3]).is_none() {
                continue;
            }

            return Ok(Some(Account { name: parts[0].to_string(), uid: parts[2].to_string(), gid: parts[3].to_string() }));
        }

        Ok(None)
    }

    pub(crate) fn lookup(name: &str) -> Result<Account> {
        find_user(0, name)?.ok_or_else(|| unknown_user(name))
    }

    pub(crate) fn lookup_id(uid: &str) -> Result<Account> {
        let Some(number) = atoi(uid) else {
            return Err(Error::message(gocompat::sprintf!("strconv.Atoi: parsing %q: invalid syntax", uid)));
        };

        find_user(2, &number.to_string())?.ok_or_else(|| unknown_userid(number))
    }

    pub(crate) fn lookup_group(name: &str) -> Result<String> {
        for line in lines(GROUPS)? {
            if line.is_empty() || line.starts_with('#') || line.matches(':').count() < 3 {
                continue;
            }

            let parts: Vec<&str> = line.splitn(4, ':').collect();
            if parts.len() < 4 || parts[0].is_empty() || parts[0] != name || parts[0].starts_with(['+', '-']) {
                continue;
            }

            if atoi(parts[2]).is_some() {
                return Ok(parts[2].to_string());
            }
        }

        Err(unknown_group(name))
    }

    /// The primary group first, then every group whose member list names the account.
    pub(crate) fn group_ids(account: &Account) -> Result<Vec<String>> {
        let primary = atoi(&account.gid);
        let mut groups = vec![account.gid.clone()];
        let name = account.name.as_str();

        for line in lines(GROUPS)? {
            if line.is_empty() || line.starts_with(['#', '+', '-']) {
                continue;
            }

            let Some(cut) = line.rfind(':') else {
                continue;
            };

            if cut == line.len() - 1 || line[..cut].matches(':').count() != 2 {
                continue;
            }

            let members = &line[cut + 1..];
            let listed = members == name
                || members.starts_with(&format!("{name},"))
                || members.ends_with(&format!(",{name}"))
                || members.contains(&format!(",{name},"));
            if !listed {
                continue;
            }

            let fields: Vec<&str> = line[..cut].split(':').collect();
            if fields.len() != 3 || fields[0].is_empty() {
                continue;
            }

            let gid = fields[2];
            if atoi(gid).is_none() || atoi(gid) == primary {
                continue;
            }

            groups.push(gid.to_string());
        }

        Ok(groups)
    }
}

/// The dev host's accounts live in its directory service, as cgo's os/user reads them there.
#[cfg(not(target_os = "linux"))]
mod system {
    use std::ffi::{CStr, CString};
    use std::mem::MaybeUninit;

    use super::{Account, atoi, unknown_group, unknown_user, unknown_userid};
    use crate::{Error, Result};

    fn c(text: &str) -> Result<CString> {
        CString::new(text).map_err(|_| Error::message(format!("user: unknown user {text}")))
    }

    fn passwd(mut call: impl FnMut(*mut libc::passwd, *mut libc::c_char, usize, *mut *mut libc::passwd) -> libc::c_int) -> Option<Account> {
        let mut size = 1024;

        loop {
            let mut entry = MaybeUninit::<libc::passwd>::uninit();
            let mut buffer = vec![0 as libc::c_char; size];
            let mut found: *mut libc::passwd = std::ptr::null_mut();

            let code = call(entry.as_mut_ptr(), buffer.as_mut_ptr(), size, &mut found);
            if code == libc::ERANGE {
                size *= 2;
                continue;
            }

            if code != 0 || found.is_null() {
                return None;
            }

            let entry = unsafe { entry.assume_init() };
            let name = unsafe { CStr::from_ptr(entry.pw_name) }.to_string_lossy().into_owned();

            return Some(Account { name, uid: entry.pw_uid.to_string(), gid: entry.pw_gid.to_string() });
        }
    }

    pub(crate) fn lookup(name: &str) -> Result<Account> {
        let cname = c(name)?;

        passwd(|entry, buffer, size, found| unsafe { libc::getpwnam_r(cname.as_ptr(), entry, buffer, size, found) })
            .ok_or_else(|| unknown_user(name))
    }

    pub(crate) fn lookup_id(uid: &str) -> Result<Account> {
        let Some(number) = atoi(uid) else {
            return Err(Error::message(gocompat::sprintf!("strconv.Atoi: parsing %q: invalid syntax", uid)));
        };

        passwd(|entry, buffer, size, found| unsafe { libc::getpwuid_r(number as libc::uid_t, entry, buffer, size, found) })
            .ok_or_else(|| unknown_userid(number))
    }

    pub(crate) fn lookup_group(name: &str) -> Result<String> {
        let cname = CString::new(name).map_err(|_| unknown_group(name))?;
        let mut size = 1024;

        loop {
            let mut entry = MaybeUninit::<libc::group>::uninit();
            let mut buffer = vec![0 as libc::c_char; size];
            let mut found: *mut libc::group = std::ptr::null_mut();

            let code = unsafe { libc::getgrnam_r(cname.as_ptr(), entry.as_mut_ptr(), buffer.as_mut_ptr(), size, &mut found) };
            if code == libc::ERANGE {
                size *= 2;
                continue;
            }

            if code != 0 || found.is_null() {
                return Err(unknown_group(name));
            }

            return Ok(unsafe { entry.assume_init() }.gr_gid.to_string());
        }
    }

    pub(crate) fn group_ids(account: &Account) -> Result<Vec<String>> {
        let cname = c(&account.name)?;
        let base = atoi(&account.gid).unwrap_or_default() as libc::c_int;
        let mut count: libc::c_int = 64;

        loop {
            let mut groups = vec![0 as libc::c_int; count as usize];
            let mut found = count;

            if unsafe { libc::getgrouplist(cname.as_ptr(), base, groups.as_mut_ptr(), &mut found) } < 0 {
                count *= 2;
                continue;
            }

            groups.truncate(found as usize);

            return Ok(groups.iter().map(|gid| (*gid as u32).to_string()).collect());
        }
    }
}

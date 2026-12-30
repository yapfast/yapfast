//! Windows: what the helper does to itself, and what it checks the parent did.
//!
//! Windows has no call that confines the calling process the way Landlock
//! does; the strong walls are built by whoever starts the process. The
//! parent (`yapfast-plugins`' `spawn`) starts the helper inside an
//! **AppContainer** (a token that reaches only the files its SID was granted:
//! the store to read, the cache to write, the helper's own folder to run from;
//! no network without a capability, and it is given none) and inside a **job
//! object** (killed when Yapfast's handle closes, one process only, a commit
//! limit of the plugin budget plus headroom, every UI restriction). The helper
//! can't make either of those for itself, so here it reads them back from the
//! kernel and reports them, the way the Linux side reports the Landlock ABI it
//! got: `Ready.sandbox` says what is really on, not what the parent meant.
//!
//! What a process can do to itself, it does:
//!
//! * **Low integrity**, when the token is not an AppContainer's (which is Low
//!   already): a Low process can't write a file or key that isn't labelled Low,
//!   which is the whole user profile. The cache is labelled Low by the parent,
//!   at Medium, before the helper starts (a Low process can label nothing, and
//!   labelling takes `WRITE_OWNER`, which a folder under `C:\` doesn't give a
//!   person who isn't elevated); a helper run by hand tries it here while its
//!   token is still Medium.
//! * **Privileges removed** from the token, every one but bypass traverse
//!   checking ([`TRAVERSE_PRIVILEGE`]): without it every folder on a path is
//!   checked for the traverse right and the store can't be reached.
//! * **Mitigation policies**: no child process (seccomp's `execve` refusal), no
//!   extension points (AppInit DLLs, IMEs, Winsock providers), image loading
//!   from the system only (no remote, no Low-labelled DLLs), Microsoft-signed
//!   images only, and no win32k system calls (the helper has no window and
//!   no console). QuickJS interprets JavaScript and needs no dynamic code.
//!
//! Memory is the job's: the parent sets `JOB_OBJECT_LIMIT_JOB_MEMORY` to the
//! budget it was given plus headroom, and moves it when the budget changes.
//! Past the limit an allocation fails, the helper aborts, and the parent's
//! restart logic takes over, as on any crash.
//!
//! The describers ([`describe_job`], [`MITIGATIONS`]) are plain data and build
//! everywhere, so their tests run wherever the crate is tested; the calls into
//! Win32 are Windows's.

#![cfg_attr(
    not(windows),
    allow(
        dead_code,
        reason = "the describers are only called on Windows; their tests run everywhere"
    )
)]

/// What the kernel says about the job the helper runs in, read back with
/// `QueryInformationJobObject` on the calling process's own job.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct JobState {
    /// Whether the process is in a job at all.
    pub in_job: bool,
    /// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
    pub kill_on_close: bool,
    /// `JOB_OBJECT_LIMIT_ACTIVE_PROCESS`, and its count.
    pub active_processes: Option<u32>,
    /// `JOB_OBJECT_LIMIT_JOB_MEMORY`, in bytes.
    pub memory_bytes: Option<u64>,
    /// `JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION`.
    pub die_on_exception: bool,
    /// The `JOB_OBJECT_UILIMIT_*` bits.
    pub ui_restrictions: u32,
}

/// The eight classic UI restrictions the parent sets (its `UILIMIT_ALL`):
/// Windows 10 refuses the newer IME and INJECTION bits.
pub(super) const UI_ALL: u32 = 0xff;

/// Turns the job's state into the report's lines: what is on, and a sentence
/// for each wall that isn't.
pub(super) fn describe_job(state: &JobState) -> (Vec<String>, Vec<String>) {
    let mut applied = Vec::new();
    let mut missing = Vec::new();
    if !state.in_job {
        missing.push(
            "the helper runs outside a job object, so it would outlive a Yapfast that crashed and has no memory ceiling"
                .to_owned(),
        );
        return (applied, missing);
    }
    if state.kill_on_close {
        applied.push("job".to_owned());
    } else {
        missing.push(
            "the helper's job doesn't end with Yapfast, so it would outlive a Yapfast that crashed"
                .to_owned(),
        );
    }
    match state.active_processes {
        Some(1) => applied.push("one process".to_owned()),
        Some(count) => missing.push(format!(
            "the helper's job allows {count} processes, so an escaped guest could start another"
        )),
        None => missing.push(
            "the helper's job has no process count, so an escaped guest could start another"
                .to_owned(),
        ),
    }
    match state.memory_bytes {
        Some(bytes) => applied.push(format!("job memory {} MiB", bytes >> 20)),
        None => missing.push(
            "the helper's job has no memory ceiling, so a leak could take the machine's memory"
                .to_owned(),
        ),
    }
    if state.die_on_exception {
        applied.push("no error dialogs".to_owned());
    }
    if state.ui_restrictions & UI_ALL == UI_ALL {
        applied.push("no desktop".to_owned());
    } else {
        missing.push(
            "the helper's job lets it reach the desktop (clipboard, windows, display settings)"
                .to_owned(),
        );
    }
    (applied, missing)
}

/// One `SetProcessMitigationPolicy` call: the policy's class, the flag bits,
/// and the report's name for it. In the order they are applied; the win32k
/// lockdown last, so a helper that dies on it has everything else on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mitigation {
    pub name: &'static str,
    /// `PROCESS_MITIGATION_POLICY`.
    pub policy: i32,
    /// The first `u32` of the policy's structure: its flag bits.
    pub flags: u32,
}

/// The policies the helper sets on itself, from `<winnt.h>`.
pub(super) const MITIGATIONS: &[Mitigation] = &[
    // ProcessChildProcessPolicy: NoChildProcessCreation.
    Mitigation {
        name: "no child processes",
        policy: 13,
        flags: 1,
    },
    // ProcessDynamicCodePolicy: ProhibitDynamicCode.
    Mitigation {
        name: "no dynamic code",
        policy: 2,
        flags: 1,
    },
    // ProcessExtensionPointDisablePolicy: DisableExtensionPoints.
    Mitigation {
        name: "no extension points",
        policy: 6,
        flags: 1,
    },
    // ProcessImageLoadPolicy: NoRemoteImages | NoLowMandatoryLabelImages |
    // PreferSystem32Images.
    Mitigation {
        name: "system images only",
        policy: 10,
        flags: 1 | 2 | 4,
    },
    // ProcessSignaturePolicy: MicrosoftSignedOnly.
    Mitigation {
        name: "signed images only",
        policy: 8,
        flags: 1,
    },
    // ProcessSystemCallDisablePolicy: DisallowWin32kSystemCalls.
    Mitigation {
        name: "no win32k",
        policy: 4,
        flags: 1,
    },
];

/// The mandatory label that marks a folder Low, so a Low-integrity process may
/// write it: `ML` ace, inherited by folders and files, `NW` (no write up) for
/// `LW` (the Low level). The same string the parent writes on the cache.
pub(super) const LOW_LABEL_SDDL: &str = "S:(ML;OICI;NW;;;LW)";

/// The Low integrity level's SID.
pub(super) const LOW_INTEGRITY_SID: &str = "S-1-16-4096";

/// `SECURITY_MANDATORY_LOW_RID`.
pub(super) const LOW_RID: u32 = 0x1000;

/// The one privilege the helper keeps: "bypass traverse checking". Without it
/// Windows checks the traverse right on every folder of a path, and the
/// object manager's on every directory of `\??\C:`, so a Low token that may
/// read a file still can't reach it (error 5, even for the file's own
/// security). Chromium keeps it too for every sandbox level that opens files
/// by path; it grants nothing else.
pub(super) const TRAVERSE_PRIVILEGE: &str = "SeChangeNotifyPrivilege";

/// The report's name for the privilege step, which keeps [`TRAVERSE_PRIVILEGE`].
pub(super) const NO_PRIVILEGES: &str = "no privileges but bypass traverse checking";

/// Whether a folder's security, as SDDL, carries a Low label that makes it
/// writable at Low: a mandatory label for Low (`LW`) on the folder itself,
/// inherited by files and folders (`OI`, `CI`, not `IO`), no-write-up. The
/// parent's `spawn::windows::has_low_label` reads it the same way.
pub(super) fn has_low_label(sddl: &str) -> bool {
    let Some(start) = sddl.find("S:") else {
        return false;
    };
    sddl[start..].split('(').skip(1).any(|ace| {
        let ace = ace.split(')').next().unwrap_or_default();
        let fields: Vec<&str> = ace.split(';').collect();
        let [kind, flags, rights, _, _, sid, ..] = fields.as_slice() else {
            return false;
        };
        // Runs of two-letter codes: `CIOI` holds `CI` and `OI`, not `IO`.
        let codes = |field: &str| -> Vec<String> {
            field
                .as_bytes()
                .chunks(2)
                .map(|pair| String::from_utf8_lossy(pair).into_owned())
                .collect()
        };
        let flags = codes(flags);
        let rights = codes(rights);
        let has = |list: &[String], code: &str| list.iter().any(|item| item == code);
        *kind == "ML"
            && has(&flags, "OI")
            && has(&flags, "CI")
            && !has(&flags, "IO")
            && (rights.is_empty() || has(&rights, "NW"))
            && (*sid == "LW" || *sid == "S-1-16-4096")
    })
}

#[cfg(windows)]
pub(super) use live::{apply, diagnose, diagnostics};

#[cfg(windows)]
mod live {
    use std::path::Path;

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_SUCCESS, GetLastError, HANDLE, HLOCAL, LUID, LocalFree,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW,
        SE_FILE_OBJECT, SetNamedSecurityInfoW,
    };
    use windows_sys::Win32::Security::{
        AdjustTokenPrivileges, DuplicateTokenEx, GetSecurityDescriptorSacl, GetSidSubAuthority,
        GetSidSubAuthorityCount, GetTokenInformation, LABEL_SECURITY_INFORMATION,
        LookupPrivilegeValueW, PSID, SE_PRIVILEGE_ENABLED, SE_PRIVILEGE_REMOVED,
        SecurityImpersonation, SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_PRIVILEGES,
        TOKEN_DUPLICATE, TOKEN_MANDATORY_LABEL, TOKEN_PRIVILEGES, TOKEN_QUERY, TokenImpersonation,
        TokenIntegrityLevel, TokenIsAppContainer, TokenPrivileges,
    };
    use windows_sys::Win32::System::JobObjects::{
        IsProcessInJob, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
        JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_JOB_MEMORY,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_UI_RESTRICTIONS,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicUIRestrictions,
        JobObjectExtendedLimitInformation, QueryInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, GetProcessMitigationPolicy, OpenProcessToken,
        OpenThreadToken, SetProcessMitigationPolicy, SetThreadToken,
    };

    use super::super::{Paths, Report};
    use super::{JobState, LOW_INTEGRITY_SID, LOW_LABEL_SDDL, LOW_RID, MITIGATIONS};

    /// `SE_GROUP_INTEGRITY`, from `<winnt.h>`: the attribute a mandatory label's
    /// SID carries.
    const SE_GROUP_INTEGRITY: u32 = 0x20;

    /// A Win32 error as text: the code, which the log reader can look up.
    fn last_error() -> std::io::Error {
        std::io::Error::last_os_error()
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn wide_path(path: &Path) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub(in super::super) fn apply(paths: &Paths) -> Report {
        let mut report = Report::default();
        // What the parent made, read back.
        let (applied, missing) = super::describe_job(&job_state());
        report.applied.extend(applied);
        report.missing.extend(missing);

        // Before anything is put on: whether the plain token reads the store.
        // A failure here is not the sandbox's doing, and the line says so.
        for store in &paths.read {
            if let Err(reason) = store_readable(store) {
                report.missing.push(format!(
                    "before any sandbox step the helper already can't read the plugin store `{}` ({reason})",
                    store.display()
                ));
            }
        }
        if paths.level > 0 {
            report.missing.push(format!(
                "start-up level {}: Yapfast found the full sandbox stopped the helper reading the plugin store, so {}",
                paths.level,
                if paths.level == 1 {
                    "the helper keeps its token (no Low integrity, no privileges removed)"
                } else {
                    "the helper puts nothing on itself but the job"
                }
            ));
        }

        // Every right the steps below use: the probes copy the token
        // (TOKEN_DUPLICATE), the steps adjust it. Opened once, now, because
        // a token lowered to Low can no longer open itself for a change: the
        // token object keeps the Medium label it was made with, and Medium's
        // no-write-up refuses Low the adjust rights.
        let token = match open_token() {
            Ok(token) => token,
            Err(reason) => {
                report.missing.push(reason);
                if paths.level < 2 {
                    mitigations(&mut report);
                }
                return report;
            }
        };
        let in_container = is_app_container(token.0);
        report
            .applied
            .push(format!("token: {}", token_summary(token.0)));
        if in_container {
            report.applied.push("appcontainer".to_owned());
        } else {
            report.missing.push(
                "the helper runs outside an AppContainer, so it can read any file the person can"
                    .to_owned(),
            );
        }
        if paths.level == 0 {
            // The cache is labelled Low by Yapfast, at Medium, before the
            // helper starts. A helper on its own (a hand-run check) tries it
            // here, while its token is still Medium: at Low it couldn't.
            for cache in &paths.write {
                if is_low(cache) {
                    continue;
                }
                let reason = if in_container {
                    format!(
                        "`{}` is not labelled Low, and Yapfast labels it before the helper starts",
                        cache.display()
                    )
                } else {
                    match label_low(cache) {
                        Ok(()) => continue,
                        Err(reason) => reason,
                    }
                };
                report.missing.push(format!(
                    "{reason}, so the helper at Low integrity can't write its sandbox scratch folder"
                ));
            }
        }
        let mut low_ok = false;
        if paths.level == 0 && !in_container {
            // Each step is tried on a copy of the token first, on a thread
            // that acts as it, and taken only when the plugin store is still
            // readable.
            match probe(token.0, &paths.read, Step::LowIntegrity) {
                Probe::Unreadable(reason) => report.missing.push(format!(
                    "low integrity was left off: with it the helper can't read the plugin store ({reason})"
                )),
                Probe::Readable | Probe::Untried(_) => match lower_integrity(token.0) {
                    Ok(()) => {
                        low_ok = true;
                        report.applied.push("low integrity".to_owned());
                    }
                    Err(reason) => report.missing.push(reason),
                },
            }
        }
        if paths.level == 0 {
            // Privileges are probed on the token they will really be removed
            // from: with integrity lowered too, when it was.
            let step = if low_ok {
                Step::Both { traverse: true }
            } else {
                Step::NoPrivileges { traverse: true }
            };
            match probe(token.0, &paths.read, step) {
                Probe::Unreadable(reason) => report.missing.push(format!(
                    "removing privileges was left off: without them the helper can't read the plugin store ({reason})"
                )),
                Probe::Readable | Probe::Untried(_) => match remove_privileges(token.0, true) {
                    Ok(()) => report.applied.push(super::NO_PRIVILEGES.to_owned()),
                    Err(reason) => report.missing.push(reason),
                },
            }
        }
        report
            .applied
            .push(format!("token after: {}", token_summary(token.0)));
        drop(token);
        if paths.level < 2 {
            mitigations(&mut report);
        }
        for store in &paths.read {
            if let Err(reason) = store_readable(store) {
                report.missing.push(format!(
                    "the helper can't read the plugin store `{}` ({reason}), so no plugin can start",
                    store.display()
                ));
            }
        }
        for cache in &paths.write {
            if let Err(error) = cache_writable(cache) {
                report.missing.push(format!(
                    "the helper can't write its sandbox scratch folder `{}` ({error})",
                    cache.display()
                ));
            }
        }
        report
    }

    /// Makes and deletes a file in `cache`, as the sandbox scratch folder will. The
    /// error names the step, since each needs a different right.
    fn cache_writable(cache: &Path) -> std::io::Result<()> {
        let step = |what: &'static str| {
            move |error: std::io::Error| {
                std::io::Error::new(error.kind(), format!("{what}: {error}"))
            }
        };
        let probe = cache.join(format!(".write-check-{}", std::process::id()));
        std::fs::write(&probe, b"ok").map_err(step("making a file"))?;
        std::fs::remove_file(&probe).map_err(step("deleting it"))
    }

    /// A step of the sandbox the helper puts on its own token.
    #[derive(Clone, Copy)]
    enum Step {
        LowIntegrity,
        /// Every privilege removed; `traverse` keeps bypass traverse checking.
        NoPrivileges {
            traverse: bool,
        },
        /// Both, on one token.
        Both {
            traverse: bool,
        },
    }

    /// What a probe found.
    enum Probe {
        /// The store reads with the step on.
        Readable,
        /// The step stops the store being read: why.
        Unreadable(String),
        /// The step couldn't be tried on a copy: why. The step is taken
        /// anyway; Yapfast's start-up self-test is the check behind this one.
        Untried(String),
    }

    impl Probe {
        fn line(&self) -> String {
            match self {
                Probe::Readable => "ok".to_owned(),
                Probe::Unreadable(reason) => format!("ERR {reason}"),
                Probe::Untried(reason) => format!("untried: {reason}"),
            }
        }
    }

    /// Whether `store` can be listed and read: the parent's canary file, and
    /// the first file of the first entry. A store that doesn't exist yet
    /// passes. The error says what was refused and what the token and the
    /// file's own security look like.
    fn store_readable(store: &Path) -> Result<(), String> {
        let refused = |path: &Path, error: std::io::Error| {
            format!(
                "{}: {error} (code {}); {}",
                path.display(),
                error.raw_os_error().unwrap_or(0),
                diagnose(path, &error)
            )
        };
        match super::super::canary(store) {
            Ok(()) => {}
            // No store yet: nothing to read.
            Err((error, path)) if error.kind() == std::io::ErrorKind::NotFound && path == store => {
                return Ok(());
            }
            Err((error, path)) => return Err(refused(&path, error)),
        }
        let entries = std::fs::read_dir(store).map_err(|error| refused(store, error))?;
        for entry in entries.flatten().take(3) {
            let path = entry.path();
            let file = if path.is_dir() {
                // A module's folder: its first file.
                std::fs::read_dir(&path)
                    .map_err(|error| refused(&path, error))?
                    .flatten()
                    .map(|inner| inner.path())
                    .find(|inner| inner.is_file())
            } else {
                Some(path)
            };
            if let Some(file) = file {
                std::fs::metadata(&file).map_err(|error| refused(&file, error))?;
                let mut byte = [0u8; 1];
                let mut open = std::fs::File::open(&file).map_err(|error| refused(&file, error))?;
                std::io::Read::read(&mut open, &mut byte).map_err(|error| refused(&file, error))?;
            }
        }
        Ok(())
    }

    /// The token this process holds, in words: for a log that has to say
    /// which wall was in the way.
    fn token_summary(token: HANDLE) -> String {
        fn class(token: HANDLE, class: i32) -> Option<Vec<u8>> {
            let mut needed = 0;
            // SAFETY: a size query.
            unsafe { GetTokenInformation(token, class, std::ptr::null_mut(), 0, &raw mut needed) };
            if needed == 0 {
                return None;
            }
            let mut buffer = vec![0u8; needed as usize];
            // SAFETY: a buffer of the size the first call asked for.
            let read = unsafe {
                GetTokenInformation(
                    token,
                    class,
                    buffer.as_mut_ptr().cast(),
                    needed,
                    &raw mut needed,
                )
            };
            (read != 0).then_some(buffer)
        }
        fn word(token: HANDLE, class_id: i32) -> Option<u32> {
            class(token, class_id)
                .and_then(|bytes| bytes.get(..4)?.try_into().ok().map(u32::from_ne_bytes))
        }
        // TOKEN_INFORMATION_CLASS: TokenType 8, TokenElevation 20.
        let integrity = integrity_rid(token).map_or("?".to_owned(), |rid| format!("{rid:#x}"));
        let kind = match word(token, 8) {
            Some(1) => "primary",
            Some(2) => "impersonation",
            _ => "?",
        };
        let elevated = word(token, 20).is_some_and(|flag| flag != 0);
        // TokenRestrictedSids 11, TokenGroups 2: a TOKEN_GROUPS starts with a count.
        let restricted = word(token, 11).unwrap_or(0);
        let groups = word(token, 2).unwrap_or(0);
        let privileges = class(token, TokenPrivileges)
            .and_then(|bytes| bytes.get(..4)?.try_into().ok().map(u32::from_ne_bytes))
            .unwrap_or(0);
        format!(
            "integrity {integrity}, {kind}, elevated {elevated}, appcontainer {}, restricted SIDs {restricted}, groups {groups}, privileges {privileges}",
            is_app_container(token)
        )
    }

    /// Why `path` couldn't be read, as far as the token and the file say.
    pub(in super::super) fn diagnose(path: &Path, error: &std::io::Error) -> String {
        let token = open_query_token()
            .map(|token| token_summary(token.0))
            .unwrap_or_else(|reason| reason);
        format!(
            "error {} ({error}); token acting: {token}; file: {}",
            error.raw_os_error().unwrap_or(0),
            file_security(path)
        )
    }

    /// A file's owner, DACL and label as SDDL, with the machine's part of
    /// every long SID left out.
    fn file_security(path: &Path) -> String {
        use windows_sys::Win32::Security::{DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION};
        match security_sddl(
            path,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION,
        ) {
            Ok(sddl) => short_sids(&sddl),
            Err(reason) => reason,
        }
    }

    /// The parts `what` of `path`'s security descriptor, as SDDL. Reading
    /// them takes `READ_CONTROL`, which a file's owner always holds.
    fn security_sddl(path: &Path, what: u32) -> Result<String, String> {
        use windows_sys::Win32::Security::Authorization::{
            ConvertSecurityDescriptorToStringSecurityDescriptorW, GetNamedSecurityInfoW,
        };
        let name = wide_path(path);
        let mut descriptor = std::ptr::null_mut();
        // SAFETY: a NUL-terminated path; the descriptor is LocalAlloc'd on
        // success and freed by `Local`.
        let code = unsafe {
            GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                what,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut descriptor,
            )
        };
        let descriptor = Local(descriptor);
        if code != ERROR_SUCCESS {
            return Err(format!("its security can't be read (error {code})"));
        }
        let mut text: *mut u16 = std::ptr::null_mut();
        // SAFETY: a descriptor the call above made; the string is LocalAlloc'd.
        let converted = unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor.0,
                1,
                what,
                &raw mut text,
                std::ptr::null_mut(),
            )
        };
        if converted == 0 || text.is_null() {
            return Err(format!(
                "its security can't be written out ({})",
                last_error()
            ));
        }
        let text = Local(text.cast());
        // SAFETY: a NUL-terminated UTF-16 string the call made.
        let sddl = unsafe {
            let mut length = 0;
            while *text.0.cast::<u16>().add(length) != 0 {
                length += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(text.0.cast::<u16>(), length))
        };
        Ok(sddl)
    }

    /// `S-1-5-21-a-b-c-RID` as `S-1-5-21-X-RID`: what a log needs to say whose
    /// entry it is, without the machine's identity.
    fn short_sids(text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find("S-1-5-21-") {
            out.push_str(&rest[..at]);
            let tail = &rest[at + "S-1-5-21-".len()..];
            let parts: Vec<&str> = tail.splitn(4, '-').collect();
            if parts.len() == 4
                && parts[..3]
                    .iter()
                    .all(|part| part.chars().all(|c| c.is_ascii_digit()))
            {
                out.push_str("S-1-5-21-X-");
                rest = parts[3];
            } else {
                out.push_str("S-1-5-21-");
                rest = tail;
            }
        }
        out.push_str(rest);
        out
    }

    /// Applies `step` to a copy of `token` and reads the store as that copy.
    /// The copy needs `TOKEN_DUPLICATE` on `token`; without it nothing is
    /// tried, and the answer says so rather than passing.
    fn probe(token: HANDLE, stores: &[std::path::PathBuf], step: Step) -> Probe {
        if stores.is_empty() {
            return Probe::Readable;
        }
        let stores = stores.to_vec();
        probe_with(token, step, move || {
            stores.iter().try_for_each(|store| store_readable(store))
        })
    }

    /// Runs `read` on a thread acting as a copy of `token` with `step` on.
    fn probe_with(
        token: HANDLE,
        step: Step,
        read: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) -> Probe {
        let mut copy: HANDLE = std::ptr::null_mut();
        // SAFETY: a live token, no attributes, and a handle the call writes on
        // success; MAXIMUM_ALLOWED (0x02000000) asks for every right it may.
        let made = unsafe {
            DuplicateTokenEx(
                token,
                0x0200_0000,
                std::ptr::null(),
                SecurityImpersonation,
                TokenImpersonation,
                &raw mut copy,
            )
        };
        if made == 0 {
            return Probe::Untried(format!("the token could not be copied ({})", last_error()));
        }
        let copy = Owned(copy);
        let applied = match step {
            Step::LowIntegrity => lower_integrity(copy.0),
            Step::NoPrivileges { traverse } => remove_privileges(copy.0, traverse),
            Step::Both { traverse } => {
                lower_integrity(copy.0).and_then(|()| remove_privileges(copy.0, traverse))
            }
        };
        if let Err(reason) = applied {
            return Probe::Untried(format!("the step failed on the copy ({reason})"));
        }
        let handle = copy.0 as usize;
        std::thread::spawn(move || {
            // SAFETY: a null thread pointer means the calling thread; the
            // token is an impersonation token that outlives this thread.
            if unsafe { SetThreadToken(std::ptr::null(), handle as HANDLE) } == 0 {
                return Probe::Untried(format!(
                    "the thread could not act as the copy ({})",
                    last_error()
                ));
            }
            match read() {
                Ok(()) => Probe::Readable,
                Err(reason) => Probe::Unreadable(reason),
            }
        })
        .join()
        .unwrap_or_else(|_| Probe::Untried("the probe thread panicked".to_owned()))
    }

    /// The job the calling process is in, if any, and its limits.
    fn job_state() -> JobState {
        let mut state = JobState::default();
        let mut in_job = 0;
        // SAFETY: a null job handle asks about the calling process's own job;
        // `in_job` is written by the call.
        let asked =
            unsafe { IsProcessInJob(GetCurrentProcess(), std::ptr::null_mut(), &raw mut in_job) };
        if asked == 0 || in_job == 0 {
            return state;
        }
        state.in_job = true;
        // SAFETY: zeroed plain-data structures of the sizes passed; a null job
        // handle names the calling process's job.
        unsafe {
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            if QueryInformationJobObject(
                std::ptr::null_mut(),
                JobObjectExtendedLimitInformation,
                (&raw mut limits).cast(),
                size,
                std::ptr::null_mut(),
            ) != 0
            {
                let flags = limits.BasicLimitInformation.LimitFlags;
                state.kill_on_close = flags & JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE != 0;
                state.die_on_exception = flags & JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION != 0;
                if flags & JOB_OBJECT_LIMIT_ACTIVE_PROCESS != 0 {
                    state.active_processes = Some(limits.BasicLimitInformation.ActiveProcessLimit);
                }
                if flags & JOB_OBJECT_LIMIT_JOB_MEMORY != 0 {
                    state.memory_bytes = Some(limits.JobMemoryLimit as u64);
                }
            }
            let mut ui: JOBOBJECT_BASIC_UI_RESTRICTIONS = std::mem::zeroed();
            if QueryInformationJobObject(
                std::ptr::null_mut(),
                JobObjectBasicUIRestrictions,
                (&raw mut ui).cast(),
                std::mem::size_of::<JOBOBJECT_BASIC_UI_RESTRICTIONS>() as u32,
                std::ptr::null_mut(),
            ) != 0
            {
                state.ui_restrictions = ui.UIRestrictionsClass;
            }
        }
        state
    }

    /// A handle that closes with it.
    struct Owned(HANDLE);

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: a handle this process opened and owns.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Memory `LocalAlloc` gave, freed with it.
    struct Local(*mut core::ffi::c_void);

    impl Drop for Local {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: a block a Win32 call allocated for us with LocalAlloc.
                unsafe { LocalFree(self.0 as HLOCAL) };
            }
        }
    }

    /// The helper's token with every right the steps and their probes use.
    /// A token that refuses the copy right gets the steps without it: then
    /// the probes say they were not tried, and the steps still go on.
    fn open_token() -> Result<Owned, String> {
        let adjust = TOKEN_QUERY | TOKEN_ADJUST_DEFAULT | TOKEN_ADJUST_PRIVILEGES;
        open_token_for(adjust | TOKEN_DUPLICATE)
            .or_else(|_| open_token_for(adjust))
            .map_err(|error| {
            format!(
                "the helper's token could not be opened ({error}), so its integrity level and privileges stay as they are"
            )
        })
    }

    /// The helper's token to read only: what a helper already at Low can
    /// still open (reading isn't refused up, writing is).
    /// The token the calling thread acts as, to read only: the thread's own
    /// when it impersonates one (a probe's lowered copy), else the
    /// process's. Reading isn't refused up, so a helper already at Low can
    /// still open it.
    fn open_query_token() -> Result<Owned, String> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: the pseudo-handle of this thread; `token` is written on
        // success. OpenAsSelf: the check is made as the process, so a thread
        // acting as a Low copy may still read its own token.
        if unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &raw mut token) } != 0 {
            return Ok(Owned(token));
        }
        open_token_for(TOKEN_QUERY)
            .map_err(|error| format!("the helper's token could not be read ({error})"))
    }

    fn open_token_for(access: u32) -> std::io::Result<Owned> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: the pseudo-handle for the current process; `token` is
        // written on success.
        if unsafe { OpenProcessToken(GetCurrentProcess(), access, &raw mut token) } == 0 {
            return Err(last_error());
        }
        Ok(Owned(token))
    }

    fn is_app_container(token: HANDLE) -> bool {
        let mut flag: u32 = 0;
        let mut written = 0;
        // SAFETY: `flag` is the DWORD this class writes.
        let asked = unsafe {
            GetTokenInformation(
                token,
                TokenIsAppContainer,
                (&raw mut flag).cast(),
                std::mem::size_of::<u32>() as u32,
                &raw mut written,
            )
        };
        asked != 0 && flag != 0
    }

    /// The token's integrity RID, if it can be read.
    fn integrity_rid(token: HANDLE) -> Option<u32> {
        let mut needed = 0;
        // SAFETY: a size query; the buffer may be null when its size is zero.
        unsafe {
            GetTokenInformation(
                token,
                TokenIntegrityLevel,
                std::ptr::null_mut(),
                0,
                &raw mut needed,
            );
        }
        if needed == 0 {
            return None;
        }
        let mut buffer = vec![0u8; needed as usize];
        // SAFETY: a buffer of the size the first call asked for.
        let read = unsafe {
            GetTokenInformation(
                token,
                TokenIntegrityLevel,
                buffer.as_mut_ptr().cast(),
                needed,
                &raw mut needed,
            )
        };
        if read == 0 {
            return None;
        }
        // SAFETY: the buffer holds a TOKEN_MANDATORY_LABEL whose SID the
        // two calls read inside it.
        unsafe {
            let label = buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>();
            let sid = (*label).Label.Sid;
            let count = *GetSidSubAuthorityCount(sid);
            if count == 0 {
                return None;
            }
            Some(*GetSidSubAuthority(sid, u32::from(count) - 1))
        }
    }

    /// Drops the token to Low integrity. A process may lower its own level
    /// and never raise it again.
    fn lower_integrity(token: HANDLE) -> Result<(), String> {
        if integrity_rid(token).is_some_and(|rid| rid <= LOW_RID) {
            return Ok(());
        }
        let mut sid: PSID = std::ptr::null_mut();
        let text = wide(LOW_INTEGRITY_SID);
        // SAFETY: a NUL-terminated SID string; `sid` is LocalAlloc'd on success.
        if unsafe { ConvertStringSidToSidW(text.as_ptr(), &raw mut sid) } == 0 {
            return Err(format!(
                "the Low integrity SID could not be made ({}), so the helper keeps its integrity level",
                last_error()
            ));
        }
        let sid = Local(sid);
        let label = TOKEN_MANDATORY_LABEL {
            Label: windows_sys::Win32::Security::SID_AND_ATTRIBUTES {
                Sid: sid.0,
                Attributes: SE_GROUP_INTEGRITY,
            },
        };
        // SAFETY: `label` is complete and its SID lives for the call; the
        // length is the structure's plus the SID's, as the class wants.
        let set = unsafe {
            let length = std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32
                + windows_sys::Win32::Security::GetLengthSid(sid.0);
            SetTokenInformation(
                token,
                TokenIntegrityLevel,
                (&raw const label).cast(),
                length,
            )
        };
        if set == 0 {
            return Err(format!(
                "the helper could not drop to Low integrity ({})",
                last_error()
            ));
        }
        Ok(())
    }

    /// Labels `path` Low, so a Low-integrity process may write under it.
    /// Public to the crate's Windows tests through `sandbox-check`; the
    /// parent has the same code for the AppContainer path.
    fn label_low(path: &Path) -> Result<(), String> {
        let sddl = wide(LOW_LABEL_SDDL);
        let mut descriptor = std::ptr::null_mut();
        // SAFETY: a NUL-terminated SDDL string; the descriptor is LocalAlloc'd
        // on success and freed by `Local`.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &raw mut descriptor,
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(format!(
                "the Low label could not be made ({}) for `{}`",
                last_error(),
                path.display()
            ));
        }
        let descriptor = Local(descriptor);
        let mut present = 0;
        let mut defaulted = 0;
        let mut sacl = std::ptr::null_mut();
        // SAFETY: a descriptor the call above made; the out-parameters are
        // written by the call.
        if unsafe {
            GetSecurityDescriptorSacl(
                descriptor.0,
                &raw mut present,
                &raw mut sacl,
                &raw mut defaulted,
            )
        } == 0
            || present == 0
        {
            return Err(format!(
                "the Low label has no SACL ({}) for `{}`",
                last_error(),
                path.display()
            ));
        }
        let name = wide_path(path);
        // SAFETY: a NUL-terminated path and a SACL inside a live descriptor.
        let error = unsafe {
            SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                LABEL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
                sacl,
            )
        };
        if error != ERROR_SUCCESS {
            return Err(format!(
                "`{}` could not be labelled Low by the helper (error {error}; labelling takes WRITE_OWNER on it, which a folder under C:\\ does not give a person who is not elevated)",
                path.display()
            ));
        }
        Ok(())
    }

    /// Removes every privilege the token holds, but bypass traverse checking
    /// when `traverse` says to keep it.
    fn remove_privileges(token: HANDLE, traverse: bool) -> Result<(), String> {
        let keep = if traverse { traverse_luid() } else { None };
        let mut needed = 0;
        // SAFETY: a size query.
        unsafe {
            GetTokenInformation(
                token,
                TokenPrivileges,
                std::ptr::null_mut(),
                0,
                &raw mut needed,
            );
        }
        if needed == 0 {
            return Err(format!(
                "the helper's privileges could not be read ({})",
                last_error()
            ));
        }
        let mut buffer = vec![0u8; needed as usize];
        // SAFETY: a buffer of the size the first call asked for.
        let read = unsafe {
            GetTokenInformation(
                token,
                TokenPrivileges,
                buffer.as_mut_ptr().cast(),
                needed,
                &raw mut needed,
            )
        };
        if read == 0 {
            return Err(format!(
                "the helper's privileges could not be read ({})",
                last_error()
            ));
        }
        // SAFETY: the buffer holds a TOKEN_PRIVILEGES whose array runs on past
        // the structure's one declared element, inside the buffer.
        unsafe {
            let privileges = buffer.as_mut_ptr().cast::<TOKEN_PRIVILEGES>();
            let count = (*privileges).PrivilegeCount as usize;
            if count == 0 {
                return Ok(());
            }
            let first = (*privileges).Privileges.as_mut_ptr();
            for index in 0..count {
                let entry = &mut *first.add(index);
                let kept = keep.is_some_and(|luid| {
                    luid.LowPart == entry.Luid.LowPart && luid.HighPart == entry.Luid.HighPart
                });
                // The kept one is passed back enabled, as a token has it by
                // default; every other is removed for good.
                entry.Attributes = if kept {
                    SE_PRIVILEGE_ENABLED
                } else {
                    SE_PRIVILEGE_REMOVED
                };
            }
            if AdjustTokenPrivileges(
                token,
                0,
                privileges,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) == 0
                || GetLastError() != ERROR_SUCCESS
            {
                return Err(format!(
                    "the helper's privileges could not be removed ({})",
                    last_error()
                ));
            }
        }
        Ok(())
    }

    /// The LUID of [`super::TRAVERSE_PRIVILEGE`] on this machine.
    fn traverse_luid() -> Option<LUID> {
        let name = wide(super::TRAVERSE_PRIVILEGE);
        let mut luid = LUID {
            LowPart: 0,
            HighPart: 0,
        };
        // SAFETY: a NUL-terminated name and a LUID the call writes.
        (unsafe { LookupPrivilegeValueW(std::ptr::null(), name.as_ptr(), &raw mut luid) } != 0)
            .then_some(luid)
    }

    /// Whether `path` carries the Low label that lets a Low token write it.
    fn is_low(path: &Path) -> bool {
        label_sddl(path).is_some_and(|sddl| super::has_low_label(&sddl))
    }

    /// `path`'s mandatory label as SDDL, if its security can be read.
    fn label_sddl(path: &Path) -> Option<String> {
        security_sddl(path, LABEL_SECURITY_INFORMATION).ok()
    }

    /// Whether `path` opens with `access` for this token: `WRITE_OWNER` is
    /// what labelling takes, `WRITE_DAC` what granting takes.
    fn can_open(path: &Path, access: u32) -> String {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_BACKUP_SEMANTICS, without which a folder doesn't open.
        match std::fs::OpenOptions::new()
            .access_mode(access)
            .custom_flags(0x0200_0000)
            .open(path)
        {
            Ok(_) => "yes".to_owned(),
            Err(error) => format!("no ({error})"),
        }
    }

    /// `yapfast-plugins sandbox-diag`'s lines: what this token is, what the
    /// cache and the store say about themselves, whether this token could
    /// label the cache, and whether the store reads with each token step on a
    /// copy, privileges removed with and without bypass traverse checking.
    /// Nothing is changed: every step is tried on a copy.
    pub(in super::super) fn diagnostics(store: &Path, cache: &Path) -> Vec<String> {
        const READ_CONTROL: u32 = 0x0002_0000;
        const WRITE_DAC: u32 = 0x0004_0000;
        const WRITE_OWNER: u32 = 0x0008_0000;
        let mut lines = Vec::new();
        let token = open_token();
        lines.push(format!(
            "token={}",
            token
                .as_ref()
                .map_or_else(Clone::clone, |token| token_summary(token.0))
        ));
        lines.push(format!("cache.security={}", file_security(cache)));
        lines.push(format!("cache.low={}", is_low(cache)));
        lines.push(format!(
            "cache.write_owner={}",
            can_open(cache, WRITE_OWNER | READ_CONTROL)
        ));
        lines.push(format!(
            "cache.write_dac={}",
            can_open(cache, WRITE_DAC | READ_CONTROL)
        ));
        if let Some(parent) = cache.parent() {
            lines.push(format!("data.security={}", file_security(parent)));
        }
        lines.push(format!("store.security={}", file_security(store)));
        lines.push(format!(
            "canary.security={}",
            file_security(&store.join(".canary"))
        ));
        lines.push(format!(
            "store.read={}",
            store_readable(store)
                .map_or_else(|reason| format!("ERR {reason}"), |()| "ok".to_owned())
        ));
        let stores = [store.to_path_buf()];
        for (name, step) in [
            ("low", Step::LowIntegrity),
            (
                "no_privileges_keep_traverse",
                Step::NoPrivileges { traverse: true },
            ),
            ("no_privileges_all", Step::NoPrivileges { traverse: false }),
            (
                "low_no_privileges_keep_traverse",
                Step::Both { traverse: true },
            ),
            ("low_no_privileges_all", Step::Both { traverse: false }),
        ] {
            let line = match &token {
                Ok(token) => probe(token.0, &stores, step).line(),
                Err(reason) => format!("untried: {reason}"),
            };
            lines.push(format!("step.{name}={line}"));
        }
        if let Ok(token) = &token {
            isolate(token.0, store, &mut lines);
        }
        lines
    }

    /// Which part of the store's security a Low token trips on: files made
    /// now beside the store (no grant), with the AppContainer's grant, with
    /// an ALL APPLICATION PACKAGES grant, and a copy of the canary made in
    /// the store itself (its grant inherited), each read at Low. Everything
    /// made here is deleted again.
    fn isolate(token: HANDLE, store: &Path, lines: &mut Vec<String>) {
        if let Some(data) = store.parent().and_then(Path::parent) {
            lines.push(format!("data.security={}", file_security(data)));
        }
        lines.push(format!(
            "low.list_store={}",
            probe_with(token, Step::LowIntegrity, {
                let store = store.to_path_buf();
                move || {
                    std::fs::read_dir(&store)
                        .map(|_| ())
                        .map_err(|error| format!("{}: {error}", store.display()))
                }
            })
            .line()
        ));
        let Some(plugins) = store.parent() else {
            return;
        };
        let folder = plugins.join(format!(".diag-{}", std::process::id()));
        if let Err(error) = std::fs::create_dir(&folder) {
            lines.push(format!("isolate=untried ({}: {error})", folder.display()));
            return;
        }
        let in_store = store.join(format!(".diag-{}", std::process::id()));
        let cases: [(&str, std::path::PathBuf, Option<&str>); 4] = [
            ("plain", folder.join("plain.txt"), None),
            ("package", folder.join("package.txt"), Some("package")),
            (
                "all_packages",
                folder.join("all-packages.txt"),
                Some("S-1-15-2-1"),
            ),
            ("in_store", in_store.clone(), None),
        ];
        for (name, path, grant) in cases {
            if let Err(error) = std::fs::write(&path, b"yapfast diag\n") {
                lines.push(format!("isolate.{name}=untried ({error})"));
                continue;
            }
            if let Some(grant) = grant
                && let Err(reason) = add_read_ace(&path, grant)
            {
                lines.push(format!("isolate.{name}=untried ({reason})"));
                continue;
            }
            let read = probe_with(token, Step::LowIntegrity, {
                let path = path.clone();
                move || {
                    std::fs::read(&path)
                        .map(|_| ())
                        .map_err(|error| format!("{}: {error}", path.display()))
                }
            });
            lines.push(format!(
                "isolate.{name}.low={} | {}",
                read.line(),
                file_security(&path)
            ));
        }
        let _ = std::fs::remove_file(&in_store);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// Adds an ACE granting read to `who` on `path`: `package` is the
    /// helper's AppContainer SID (derived from its name), anything else a SID
    /// string.
    fn add_read_ace(path: &Path, who: &str) -> Result<(), String> {
        use windows_sys::Win32::Security::Authorization::{
            EXPLICIT_ACCESS_W, GRANT_ACCESS, NO_MULTIPLE_TRUSTEE, SetEntriesInAclW,
            SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
        };
        use windows_sys::Win32::Security::{
            ACL, DACL_SECURITY_INFORMATION, FreeSid, NO_INHERITANCE,
        };
        /// FILE_GENERIC_READ.
        const READ: u32 = 0x0012_0089;
        let mut sid: PSID = std::ptr::null_mut();
        let from_profile = who == "package";
        if from_profile {
            let name = wide("Yapfast.PluginHelper");
            // SAFETY: a NUL-terminated name and a SID the call allocates.
            let made = unsafe {
                windows_sys::Win32::Security::Isolation::DeriveAppContainerSidFromAppContainerName(
                    name.as_ptr(),
                    &raw mut sid,
                )
            };
            if made < 0 || sid.is_null() {
                return Err(format!(
                    "the AppContainer SID could not be derived ({made:#x})"
                ));
            }
        } else {
            let text = wide(who);
            // SAFETY: a NUL-terminated SID string; `sid` is LocalAlloc'd.
            if unsafe { ConvertStringSidToSidW(text.as_ptr(), &raw mut sid) } == 0 {
                return Err(format!("{who} could not be made ({})", last_error()));
            }
        }
        let free = |sid: PSID| {
            if from_profile {
                // SAFETY: a SID the profile API allocated.
                unsafe { FreeSid(sid) };
            } else {
                drop(Local(sid));
            }
        };
        let name = wide_path(path);
        let mut old: *mut ACL = std::ptr::null_mut();
        let mut descriptor = std::ptr::null_mut();
        // SAFETY: a NUL-terminated path; the descriptor is freed by `Local`.
        let read = unsafe {
            windows_sys::Win32::Security::Authorization::GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut old,
                std::ptr::null_mut(),
                &raw mut descriptor,
            )
        };
        let _descriptor = Local(descriptor);
        if read != ERROR_SUCCESS {
            free(sid);
            return Err(format!("its ACL could not be read (error {read})"));
        }
        let entry = EXPLICIT_ACCESS_W {
            grfAccessPermissions: READ,
            grfAccessMode: GRANT_ACCESS,
            grfInheritance: NO_INHERITANCE,
            Trustee: TRUSTEE_W {
                pMultipleTrustee: std::ptr::null_mut(),
                MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_UNKNOWN,
                ptstrName: sid.cast(),
            },
        };
        let mut new: *mut ACL = std::ptr::null_mut();
        // SAFETY: one complete entry and the old ACL; the new one is freed by `Local`.
        let merged = unsafe { SetEntriesInAclW(1, &raw const entry, old, &raw mut new) };
        let new = Local(new.cast());
        if merged != ERROR_SUCCESS {
            free(sid);
            return Err(format!("its ACL could not be extended (error {merged})"));
        }
        // SAFETY: a NUL-terminated path and a complete ACL.
        let written = unsafe {
            SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                new.0.cast::<ACL>().cast_const(),
                std::ptr::null(),
            )
        };
        free(sid);
        if written != ERROR_SUCCESS {
            return Err(format!("its ACL could not be written (error {written})"));
        }
        Ok(())
    }

    /// Sets every policy in [`MITIGATIONS`], naming each that took. One the
    /// parent already set at creation (extension points, image loading) is
    /// read back and named without being set again.
    fn mitigations(report: &mut Report) {
        for mitigation in MITIGATIONS {
            // Every policy structure starts with its flags as one u32, which
            // is all these set; the rest of each structure is zero.
            let mut flags: [u32; 4] = [0, 0, 0, 0];
            // SAFETY: the buffer is at least as large as any of these policy
            // structures (each is one or two u32s), and outlives the call.
            let already = unsafe {
                GetProcessMitigationPolicy(
                    GetCurrentProcess(),
                    mitigation.policy,
                    flags.as_mut_ptr().cast(),
                    std::mem::size_of::<u32>(),
                )
            } != 0
                && flags[0] & mitigation.flags == mitigation.flags;
            if already {
                report.applied.push(mitigation.name.to_owned());
                continue;
            }
            flags = [mitigation.flags, 0, 0, 0];
            // SAFETY: as above.
            let set = unsafe {
                SetProcessMitigationPolicy(
                    mitigation.policy,
                    flags.as_ptr().cast(),
                    std::mem::size_of::<u32>(),
                )
            };
            if set != 0 {
                report.applied.push(mitigation.name.to_owned());
            } else {
                let error = last_error();
                // ERROR_WRITE_PROTECT: Windows won't lock the window system
                // away from a process that has already started using it, which
                // a helper does as soon as it loads. Everything else is
                // still on, and this wall guards a kernel interface the
                // helper never calls, so it is noted, not counted as missing.
                if mitigation.policy == 4 && error.raw_os_error() == Some(19) {
                    report
                        .applied
                        .push("no win32k (not supported in this process)".to_owned());
                } else {
                    report.missing.push(format!(
                        "the `{}` policy could not be set ({error})",
                        mitigation.name
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_job_is_reported_whole() {
        let state = JobState {
            in_job: true,
            kill_on_close: true,
            active_processes: Some(1),
            memory_bytes: Some((2048 + 256) << 20),
            die_on_exception: true,
            ui_restrictions: UI_ALL,
        };
        let (applied, missing) = describe_job(&state);
        assert_eq!(
            applied,
            [
                "job",
                "one process",
                "job memory 2304 MiB",
                "no error dialogs",
                "no desktop"
            ]
        );
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn no_job_is_one_sentence() {
        let (applied, missing) = describe_job(&JobState::default());
        assert!(applied.is_empty());
        assert_eq!(missing.len(), 1);
        assert!(missing[0].contains("outside a job object"), "{missing:?}");
    }

    #[test]
    fn each_missing_limit_is_named() {
        let state = JobState {
            in_job: true,
            kill_on_close: false,
            active_processes: Some(4),
            memory_bytes: None,
            die_on_exception: false,
            ui_restrictions: UI_ALL & !0x4,
        };
        let (applied, missing) = describe_job(&state);
        assert!(applied.is_empty(), "{applied:?}");
        assert_eq!(missing.len(), 4, "{missing:?}");
        assert!(missing.iter().any(|line| line.contains("4 processes")));
        assert!(
            missing
                .iter()
                .any(|line| line.contains("no memory ceiling"))
        );
        assert!(missing.iter().any(|line| line.contains("desktop")));
    }

    #[test]
    fn the_mitigations_end_with_the_win32k_lockdown_and_set_known_bits() {
        assert_eq!(MITIGATIONS.last().map(|m| m.name), Some("no win32k"));
        for mitigation in MITIGATIONS {
            assert!(
                mitigation.flags != 0 && mitigation.flags < 8,
                "{mitigation:?}"
            );
        }
        // The classes, from winnt.h's PROCESS_MITIGATION_POLICY.
        let classes: Vec<i32> = MITIGATIONS.iter().map(|m| m.policy).collect();
        assert_eq!(classes, [13, 2, 6, 10, 8, 4]);
    }

    #[test]
    fn the_privilege_step_keeps_bypass_traverse_checking_and_says_so() {
        assert_eq!(TRAVERSE_PRIVILEGE, "SeChangeNotifyPrivilege");
        assert!(NO_PRIVILEGES.starts_with("no privileges"));
        assert!(NO_PRIVILEGES.contains("traverse"));
    }

    #[test]
    fn the_cache_label_is_read_as_low_only_when_low_may_write_under_it() {
        assert!(has_low_label(LOW_LABEL_SDDL));
        assert!(has_low_label("S:AI(ML;OICIID;NW;;;LW)"));
        assert!(has_low_label("S:(ML;CIOI;NW;;;S-1-16-4096)"));
        assert!(!has_low_label(""));
        assert!(!has_low_label("S:(ML;;NW;;;LW)"));
        assert!(!has_low_label("S:(ML;OICIIO;NW;;;LW)"));
        assert!(!has_low_label("S:(ML;OICI;NW;;;ME)"));
        assert!(!has_low_label("S:(ML;OICI;NR;;;LW)"));
    }

    #[test]
    fn the_low_label_is_no_write_up_for_low() {
        assert_eq!(LOW_LABEL_SDDL, "S:(ML;OICI;NW;;;LW)");
        assert_eq!(LOW_INTEGRITY_SID, "S-1-16-4096");
        assert_eq!(LOW_RID, 4096);
    }
}
